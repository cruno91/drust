//! Workflows: the states that moderated content goes through, and the
//! transitions between them.

use std::collections::{BTreeMap, BTreeSet};

use rustpal_auth::{Permission, PermissionId};
use rustpal_cache::invalidate;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;

use crate::{Content, Error, NODE_LIST_TAG, Result, State, config, id_error};

pub const ADMINISTER_WORKFLOWS: PermissionId = PermissionId::new("administer workflows");

/// Workflows are stored under this prefix, followed by the workflow's ID.
pub const WORKFLOW_PREFIX: &str = "workflow.";

/// A set of states and the ways to move between them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workflow {
    pub id: String,
    pub label: String,
    pub states: Vec<WorkflowState>,
    pub transitions: Vec<Transition>,
    /// The state that new content starts from.
    pub initial: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkflowState {
    pub id: String,
    pub label: String,
    /// Visitors can see a version in this state.
    pub published: bool,
    /// Saving a version in this state makes it the live version, even while
    /// another is published.
    pub live: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transition {
    pub id: String,
    pub label: String,
    pub from: Vec<String>,
    pub to: String,
}

impl Workflow {
    /// The tag to invalidate when this workflow changes.
    pub fn cache_tag(&self) -> String {
        format!("workflow:{}", self.id)
    }

    pub fn state(&self, id: &str) -> Option<&WorkflowState> {
        self.states.iter().find(|state| state.id == id)
    }

    pub fn initial_state(&self) -> State {
        State::new(&self.initial)
    }

    /// The permission to use a transition.
    pub fn permission(&self, transition: &Transition) -> PermissionId {
        transition_permission(&self.id, &transition.id)
    }

    /// The transitions that lead to `target` from any of the states.
    pub fn leading_to<'a>(
        &'a self,
        from: &'a [State],
        target: &'a State,
    ) -> impl Iterator<Item = &'a Transition> {
        self.transitions.iter().filter(move |transition| {
            transition.to == *target.as_str()
                && from
                    .iter()
                    .any(|state| transition.from.iter().any(|id| state == id.as_str()))
        })
    }

    /// The transitions that start at any of the states, once each.
    pub fn leaving<'a>(&'a self, from: &'a [State]) -> impl Iterator<Item = &'a Transition> {
        self.transitions.iter().filter(move |transition| {
            from.iter()
                .any(|state| transition.from.iter().any(|id| state == id.as_str()))
        })
    }

    /// Checks that the workflow makes sense. Errors are keyed by form field,
    /// such as `states.1.id`.
    pub fn check(&self) -> Result<()> {
        let mut errors = BTreeMap::new();
        if let Some(error) = id_error(&self.id) {
            errors.insert("id".into(), error.into());
        }
        if self.label.trim().is_empty() {
            errors.insert("label".into(), "Enter a name.".into());
        }
        let mut ids = BTreeSet::new();
        for (index, state) in self.states.iter().enumerate() {
            if let Some(error) = id_error(&state.id) {
                errors.insert(format!("states.{index}.id"), error.into());
            } else if !ids.insert(state.id.as_str()) {
                errors.insert(
                    format!("states.{index}.id"),
                    "Another state already has this ID.".into(),
                );
            }
            if state.label.trim().is_empty() {
                errors.insert(format!("states.{index}.label"), "Enter a name.".into());
            }
            if state.published && !state.live {
                errors.insert(
                    format!("states.{index}.live"),
                    "A published state has to be the live version.".into(),
                );
            }
        }
        if !self.states.iter().any(|state| state.published) {
            errors.insert("states".into(), "Make at least one state published.".into());
        }
        if !ids.contains(self.initial.as_str()) {
            errors.insert("initial".into(), "Choose one of the states.".into());
        }
        let mut transitions = BTreeSet::new();
        for (index, transition) in self.transitions.iter().enumerate() {
            if let Some(error) = id_error(&transition.id) {
                errors.insert(format!("transitions.{index}.id"), error.into());
            } else if !transitions.insert(transition.id.as_str()) {
                errors.insert(
                    format!("transitions.{index}.id"),
                    "Another transition already has this ID.".into(),
                );
            }
            if transition.label.trim().is_empty() {
                errors.insert(format!("transitions.{index}.label"), "Enter a name.".into());
            }
            if transition.from.is_empty()
                || !transition.from.iter().all(|id| ids.contains(id.as_str()))
            {
                errors.insert(
                    format!("transitions.{index}.from"),
                    "Choose the states it starts from.".into(),
                );
            }
            if !ids.contains(transition.to.as_str()) {
                errors.insert(
                    format!("transitions.{index}.to"),
                    "Choose the state it leads to.".into(),
                );
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(Error::Invalid(errors))
        }
    }
}

pub fn transition_permission(workflow: &str, transition: &str) -> PermissionId {
    format!("use {workflow} transition {transition}").into()
}

/// The permissions to manage workflows and to use each of their transitions.
pub fn permissions(workflows: &[Workflow]) -> Vec<Permission> {
    let administer = Permission {
        id: ADMINISTER_WORKFLOWS,
        title: "Manage workflows".into(),
        provider: "workflow".into(),
        restricted: true,
    };
    std::iter::once(administer)
        .chain(transition_permissions(workflows))
        .collect()
}

fn transition_permissions(workflows: &[Workflow]) -> impl Iterator<Item = Permission> {
    workflows.iter().flat_map(|workflow| {
        workflow.transitions.iter().map(|transition| Permission {
            id: workflow.permission(transition),
            title: format!("{}: {}", workflow.label, transition.label),
            provider: "workflow".into(),
            restricted: false,
        })
    })
}

impl Content {
    pub async fn workflows(&self) -> Result<Vec<Workflow>> {
        config::list(&self.db, WORKFLOW_PREFIX).await
    }

    pub async fn workflow(&self, id: &str) -> Result<Option<Workflow>> {
        config::get(&self.db, &format!("{WORKFLOW_PREFIX}{id}")).await
    }

    /// The workflow of a content type, if it has one.
    pub async fn workflow_of(&self, content_type: &crate::ContentType) -> Result<Option<Workflow>> {
        match &content_type.workflow {
            Some(id) => Ok(Some(self.workflow(id).await?.ok_or_else(|| {
                Error::invalid("workflow", "This workflow does not exist.")
            })?)),
            None => Ok(None),
        }
    }

    pub async fn create_workflow(&self, workflow: &Workflow) -> Result<()> {
        workflow.check()?;
        let mut tx = self.db.begin().await?;
        config::create(
            &mut tx,
            &format!("{WORKFLOW_PREFIX}{}", workflow.id),
            workflow,
        )
        .await?;
        invalidate(&mut tx, &["roles".to_owned()]).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Changes a workflow. `original` is the version that was edited. A state
    /// that versions are in cannot be removed.
    pub async fn update_workflow(&self, original: &Workflow, changed: &Workflow) -> Result<()> {
        changed.check()?;
        if changed.id != original.id {
            return Err(Error::invalid("id", "The ID cannot be changed."));
        }
        let mut tx = self.db.begin().await?;
        config::update(
            &mut tx,
            &format!("{WORKFLOW_PREFIX}{}", original.id),
            original,
            changed,
        )
        .await?;
        let types = self.types_using(&mut tx, &original.id).await?;
        check_used_states(&mut tx, &types, original, changed).await?;
        let mut tags = Vec::new();
        let kept: Vec<_> = changed
            .transitions
            .iter()
            .map(|transition| changed.permission(transition).to_string())
            .collect();
        let removed = remove_permissions(&mut tx, &original.id, &kept).await?;
        if removed {
            tags.push("roles".to_owned());
        }
        tags.push(original.cache_tag());
        invalidate(&mut tx, &tags).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Deletes a workflow that no content type uses.
    pub async fn delete_workflow(&self, id: &str) -> Result<()> {
        let mut tx = self.db.begin().await?;
        let types = self.types_using(&mut tx, id).await?;
        if !types.is_empty() {
            return Err(Error::invalid(
                "form",
                format!("Content types use this workflow: {}.", types.join(", ")),
            ));
        }
        config::delete(&mut tx, &format!("{WORKFLOW_PREFIX}{id}")).await?;
        remove_permissions(&mut tx, id, &[]).await?;
        invalidate(&mut tx, &["roles".to_owned(), format!("workflow:{id}")]).await?;
        tx.commit().await?;
        Ok(())
    }

    /// The IDs of the content types that use the workflow. They are locked, so
    /// that none starts using the workflow while it is being changed.
    async fn types_using(&self, db: &mut PgConnection, workflow: &str) -> Result<Vec<String>> {
        let types = sqlx::query_scalar!(
            r#"SELECT substr(name, length('content_type.') + 1) AS "id!" FROM config
            WHERE starts_with(name, 'content_type.') AND data ->> 'workflow' = $1
            ORDER BY name FOR SHARE"#,
            workflow
        )
        .fetch_all(db)
        .await?;
        Ok(types)
    }
}

/// Refuses a change to a workflow that removes a state, or changes what it
/// means, while versions of content of these types are in it. Versions keep
/// what the state said when they were saved, so this would hide or show them.
pub async fn check_used_states(
    db: &mut PgConnection,
    types: &[String],
    original: &Workflow,
    changed: &Workflow,
) -> Result<()> {
    for state in &original.states {
        let now = changed.state(&state.id);
        let flags_change =
            now.is_some_and(|now| (now.published, now.live) != (state.published, state.live));
        if now.is_some() && !flags_change {
            continue;
        }
        let used = versions_in_state(db, types, &state.id).await?;
        if used > 0 {
            let versions = if used == 1 {
                "version uses"
            } else {
                "versions use"
            };
            return Err(Error::invalid(
                "states",
                format!(
                    "{used} {versions} the state {}. Change them first.",
                    state.label
                ),
            ));
        }
    }
    Ok(())
}

/// How many versions of content of these types are in the state.
pub(crate) async fn versions_in_state(
    db: &mut PgConnection,
    types: &[String],
    state: &str,
) -> Result<i64> {
    let count = sqlx::query_scalar!(
        r#"SELECT count(*) AS "count!" FROM revision_translation
        JOIN revision ON revision.id = revision_id
        JOIN entity ON entity.id = entity_id
        WHERE entity_type = 'node' AND bundle = ANY($1) AND state = $2"#,
        types,
        state
    )
    .fetch_one(db)
    .await?;
    Ok(count)
}

/// Makes the versions of content of these types published or not, as the
/// states say. Returns the cache tags of what changed.
pub async fn set_published(
    db: &mut PgConnection,
    types: &[String],
    published: &[String],
) -> Result<Vec<String>> {
    let changed = sqlx::query_scalar!(
        r#"UPDATE revision_translation SET published = (state = ANY($2))
        FROM revision, entity
        WHERE revision.id = revision_id AND entity.id = entity_id
            AND entity_type = 'node' AND bundle = ANY($1)
            AND published <> (state = ANY($2))
        RETURNING entity.id AS "id!""#,
        types,
        published
    )
    .fetch_all(db)
    .await?;
    if changed.is_empty() {
        return Ok(vec![]);
    }
    Ok(changed
        .into_iter()
        .map(|id| format!("node:{id}"))
        .chain([NODE_LIST_TAG.to_owned()])
        .collect())
}

/// Takes the permissions for the workflow's transitions away from the roles,
/// except those in `kept`. Returns whether any were.
async fn remove_permissions(
    db: &mut PgConnection,
    workflow: &str,
    kept: &[String],
) -> Result<bool> {
    let prefix = format!("use {workflow} transition ");
    let removed = sqlx::query!(
        "DELETE FROM role_permissions WHERE starts_with(permission, $1) AND NOT permission = ANY($2)",
        prefix,
        kept
    )
    .execute(db)
    .await?;
    Ok(removed.rows_affected() > 0)
}
