//! The administration list of content: one query that applies what the
//! visitor may see, so that pages and counts agree.

use rustpal_auth::{Account, AccountPermissions};
use sqlx::{PgConnection, QueryBuilder};

use crate::{
    Content, ContentType, Node, Result, State, Workflow,
    access::{ACCESS_CONTENT, BYPASS, VIEW_ANY_UNPUBLISHED, VIEW_OWN_UNPUBLISHED, type_permission},
    content::LANGCODE,
};

/// How many items a page of the list has.
pub const PAGE_SIZE: i64 = 50;

/// What to list. Everything is optional.
#[derive(Debug, Clone, Default)]
pub struct ContentQuery {
    /// Part of the title.
    pub text: Option<String>,
    /// Content types; none means any.
    pub types: Vec<String>,
    /// The state of the newest version.
    pub state: Option<State>,
    /// Starting at 1.
    pub page: i64,
}

/// One page of the list.
#[derive(Debug, Clone)]
pub struct ContentPage {
    pub nodes: Vec<Node>,
    pub total: i64,
    pub page: i64,
    pub pages: i64,
}

/// One way to be allowed to see a node. All its parts have to hold.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Clause {
    /// Only these content types.
    pub types: Option<Vec<String>>,
    /// Only versions in these states.
    pub states: Option<Vec<String>>,
    /// Only versions that visitors can see.
    pub published: bool,
    /// Only content of this owner.
    pub owner: Option<i64>,
}

/// Which nodes the account may see in the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Visible {
    All,
    /// Any one of the clauses is enough.
    Some(Vec<Clause>),
}

/// The rules of `Node::access` for the newest version of a node, as a filter.
/// The list shows what the account may edit, and whatever it holds a
/// transition out of the state for. With `view`, it also shows what the
/// account may only view, which is how reviewers find content. `workflows`
/// are those of the content types.
pub fn visible_filter(
    view: bool,
    account: &Account,
    permissions: &AccountPermissions,
    types: &[ContentType],
    workflows: &[Workflow],
) -> Visible {
    if permissions.check(&BYPASS).is_allowed() {
        return Visible::All;
    }
    if !permissions.check(&ACCESS_CONTENT).is_allowed() {
        return Visible::Some(vec![]);
    }
    let owner = account.id().map(|id| id.0);
    let allowed = |permission| permissions.check(&permission).is_allowed();
    let can = |verb, whose| -> Vec<String> {
        types
            .iter()
            .filter(|kind| allowed(type_permission(verb, whose, &kind.id)))
            .map(|kind| kind.id.clone())
            .collect()
    };
    let mut clauses = Vec::new();
    let any = can("edit", " any");
    if !any.is_empty() {
        clauses.push(Clause {
            types: Some(any),
            ..Clause::default()
        });
    }
    let own = can("edit", " own");
    if let (false, Some(owner)) = (own.is_empty(), owner) {
        clauses.push(Clause {
            types: Some(own),
            owner: Some(owner),
            ..Clause::default()
        });
    }
    // Transitions give sight to people who are logged in only, as in
    // `Node::access_in`.
    let team = owner.is_some();
    for kind in types.iter().filter(|_| team) {
        let workflow = kind
            .workflow
            .as_ref()
            .and_then(|id| workflows.iter().find(|workflow| workflow.id == *id));
        let Some(workflow) = workflow else { continue };
        let states: Vec<String> = workflow
            .states_viewable(permissions)
            .iter()
            .map(|state| state.as_str().to_owned())
            .collect();
        if !states.is_empty() {
            clauses.push(Clause {
                types: Some(vec![kind.id.clone()]),
                states: Some(states),
                ..Clause::default()
            });
        }
    }
    if view {
        clauses.push(Clause {
            published: true,
            ..Clause::default()
        });
        if allowed(VIEW_ANY_UNPUBLISHED) {
            return Visible::All;
        }
        if let (true, Some(owner)) = (allowed(VIEW_OWN_UNPUBLISHED), owner) {
            clauses.push(Clause {
                owner: Some(owner),
                ..Clause::default()
            });
        }
    }
    Visible::Some(clauses)
}

impl Visible {
    fn push(&self, query: &mut QueryBuilder<sqlx::Postgres>) {
        let Visible::Some(clauses) = self else {
            query.push("TRUE");
            return;
        };
        if clauses.is_empty() {
            query.push("FALSE");
            return;
        }
        query.push("(");
        for (index, clause) in clauses.iter().enumerate() {
            if index > 0 {
                query.push(" OR ");
            }
            query.push("(TRUE");
            if let Some(types) = &clause.types {
                query
                    .push(" AND entity.bundle = ANY(")
                    .push_bind(types.clone());
                query.push(")");
            }
            if let Some(states) = &clause.states {
                query
                    .push(" AND latest.state = ANY(")
                    .push_bind(states.clone());
                query.push(")");
            }
            if clause.published {
                query.push(" AND latest.published");
            }
            if let Some(owner) = clause.owner {
                query.push(" AND entity.owner_id = ").push_bind(owner);
            }
            query.push(")");
        }
        query.push(")");
    }
}

/// Adds the condition that the title has the text. This is the only place that
/// decides how the list is searched.
pub fn push_title_match(query: &mut QueryBuilder<sqlx::Postgres>, text: &str) {
    query.push("strpos(lower(latest.title), lower(");
    query.push_bind(text.trim().to_owned());
    query.push(")) > 0");
}

fn push_conditions(
    query: &mut QueryBuilder<sqlx::Postgres>,
    list: &ContentQuery,
    visible: &Visible,
) {
    query.push(
        " FROM entity JOIN revision_translation AS latest
            ON latest.revision_id = coalesce(entity.latest_revision, entity.current_revision)
            AND latest.langcode = ",
    );
    query.push_bind(LANGCODE);
    query.push(" WHERE entity.entity_type = 'node' AND ");
    visible.push(query);
    if let Some(text) = list.text.as_deref().filter(|text| !text.trim().is_empty()) {
        query.push(" AND ");
        push_title_match(query, text);
    }
    if !list.types.is_empty() {
        query
            .push(" AND entity.bundle = ANY(")
            .push_bind(list.types.clone());
        query.push(")");
    }
    if let Some(state) = &list.state {
        query.push(" AND latest.state = ").push_bind(state.clone());
    }
}

impl Content {
    /// A page of the list, newest first, with the number of items in all.
    pub async fn list(&self, list: &ContentQuery, visible: &Visible) -> Result<ContentPage> {
        let mut db = self.db.acquire().await?;
        let total = count(&mut db, list, visible).await?;
        let pages = ((total + PAGE_SIZE - 1) / PAGE_SIZE).max(1);
        let page = list.page.clamp(1, pages);
        let mut query = QueryBuilder::new("SELECT entity.id");
        push_conditions(&mut query, list, visible);
        query.push(" ORDER BY entity.created_at DESC, entity.id DESC LIMIT ");
        query.push_bind(PAGE_SIZE);
        query.push(" OFFSET ").push_bind((page - 1) * PAGE_SIZE);
        let ids: Vec<i64> = query.build_query_scalar().fetch_all(&mut *db).await?;
        drop(db);
        Ok(ContentPage {
            nodes: self.load_many(&ids).await?,
            total,
            page,
            pages,
        })
    }
}

async fn count(db: &mut PgConnection, list: &ContentQuery, visible: &Visible) -> Result<i64> {
    let mut query = QueryBuilder::new("SELECT count(*)");
    push_conditions(&mut query, list, visible);
    Ok(query.build_query_scalar().fetch_one(db).await?)
}
