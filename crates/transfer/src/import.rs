use std::collections::{BTreeMap, BTreeSet, HashMap};

use rustpal_auth::{PermissionId, PermissionRegistry, Role, RoleId, Roles};
use rustpal_core::EntityId;
use rustpal_entity::{
    AccountSettings, Content, ContentType, Error as EntityError, LANGCODE, NODE_LIST_TAG,
    TypeContext, Vocabulary, WORKFLOW_PREFIX, Workflow, check_used_states, config,
    index_references, insert_term, set_published,
};
use rustpal_extend::{Modules, SiteDefinition};
use rustpal_layout::{Block, Known as KnownLayout, Layout, Menu, Site};
use rustpal_media::{IMAGE_STYLE_PREFIX, ImageStyle};
use rustpal_views::{Known as KnownContent, View};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};

use crate::{
    Change, Items, Report, Result, Snapshot,
    references::{Kind, replace_references},
    snapshot::{EXPORT, FORMAT, fill_defaults, is_known},
};

/// Every site has these, so files without them are not a whole site.
const REQUIRED: [&str; 4] = ["blocks", "role.anonymous", "role.authenticated", "site"];

#[derive(Deserialize)]
struct RoleItem {
    label: String,
    is_admin: bool,
    permissions: Vec<String>,
}

/// Makes the setup of the site the same as the items, and deletes what is not
/// among them. Only saves anything if the result is what was `confirmed`, so
/// passing `None` shows what would happen. Returns whether it was saved.
/// `secret_key_set` says whether this site has a `SECRET_KEY`, which two-factor
/// login needs: without it, files cannot add roles that must use it.
pub async fn import(
    db: &PgPool,
    content: &Content,
    layout: &Layout,
    modules: &Modules,
    items: &Items,
    confirmed: Option<&Report>,
    secret_key_set: bool,
) -> Result<(Report, bool)> {
    let mut items = items.clone();
    // Files from before themes say nothing about them.
    let themes_missing = items
        .get("site")
        .is_some_and(|site| site.get("theme").is_none() && site.get("admin_theme").is_none());
    let search_missing = items
        .get("site")
        .is_some_and(|site| site.get("search_language").is_none());
    for (name, item) in &mut items {
        fill_defaults(name, item);
    }
    // The version is about the file, not about the site.
    let version = items.remove(EXPORT);
    let format = match &version {
        None => 1,
        Some(item) => item["format"].as_u64().unwrap_or(0),
    };
    let mut tx = db.begin().await?;
    // Nobody else changes the setup in the meantime.
    sqlx::query!("LOCK TABLE config, roles IN SHARE ROW EXCLUSIVE MODE")
        .execute(&mut *tx)
        .await?;
    let mut current = Snapshot::take(&mut tx).await?.items;
    current.remove(EXPORT);
    let mut notes = Vec::new();
    // Every site has account settings. Files from before they were exported
    // leave the site's own as they are; newer files without them mean the
    // defaults.
    if !items.contains_key("accounts") {
        let default = json!(AccountSettings::default());
        let own = current.get("accounts").filter(|_| format == 1);
        if let Some(own) = own.filter(|own| **own != default) {
            let fields = own["fields"].as_array().map_or(0, Vec::len);
            notes.push(format!(
                "This file is from before account settings were exported, so the site's account \
                 settings are kept: who may register, and {fields} profile {}.",
                if fields == 1 { "field" } else { "fields" }
            ));
        }
        items.insert("accounts".to_owned(), own.cloned().unwrap_or(default));
    }
    // Files from before themes leave the site's own themes as they are.
    if format == 1
        && themes_missing
        && let Some(own) = current.get("site").cloned()
        && let Some(site) = items.get_mut("site")
    {
        let [theme, admin] = ["theme", "admin_theme"].map(|key| own[key].clone());
        if theme != json!("default") || admin != json!("default") {
            let [first, second] = [&theme, &admin].map(|theme| theme.as_str().unwrap_or_default());
            notes.push(format!(
                "This file is from before themes, so the site keeps its themes: {first} for the \
                 site and {second} for administration pages."
            ));
        }
        site["theme"] = theme;
        site["admin_theme"] = admin;
    }
    // Files from before search say nothing about its language, so the site
    // keeps its own.
    if search_missing
        && let Some(site) = items.get_mut("site")
        && let Some(own) = current
            .get("site")
            .and_then(|own| own.get("search_language"))
    {
        site["search_language"] = own.clone();
    }
    // Files from before image styles were exported have none. They leave the
    // site's own as they are, but the ones they do have are imported.
    if (1..2).contains(&format) {
        let own: Vec<_> = current
            .iter()
            .filter(|(name, _)| name.starts_with(IMAGE_STYLE_PREFIX))
            .filter(|(name, _)| !items.contains_key(*name))
            .map(|(name, item)| (name.clone(), item.clone()))
            .collect();
        if !own.is_empty() {
            let count = own.len();
            let these = if count == 1 {
                "The image style"
            } else {
                "The image styles"
            };
            notes.push(format!(
                "This file was exported before image styles were. {these} of the site that \
                 are not in it are kept ({count})."
            ));
        }
        items.extend(own);
    } else if !items
        .keys()
        .any(|name| name.starts_with(IMAGE_STYLE_PREFIX))
    {
        let count = current
            .keys()
            .filter(|name| name.starts_with(IMAGE_STYLE_PREFIX))
            .count();
        if count > 0 {
            let all = if count == 1 {
                "the site's image style will be".to_owned()
            } else {
                format!("all {count} image styles of the site will be")
            };
            notes.push(format!(
                "This file has no image styles, so {all} deleted. Images that use them will \
                 stop working."
            ));
        }
    }
    // Files from before there were workflows have none. They leave the site's
    // own as they are.
    let mut problems = Vec::new();
    if !items.keys().any(|name| name.starts_with(WORKFLOW_PREFIX)) {
        // Only files from before workflows have permissions that the update
        // changed. Newer files without workflows are exact.
        if format == 1 {
            let editorial = format!("{WORKFLOW_PREFIX}editorial");
            let mut rewritten = items.clone();
            if rewrite_old_permissions(&mut rewritten) {
                if current.contains_key(&editorial) {
                    items = rewritten;
                    notes.push(
                        "This file is from before workflows. Permissions to publish and archive \
                         content become the editorial workflow's transitions, and roles that can \
                         create or edit content get the other transitions, as the update did."
                            .to_owned(),
                    );
                } else {
                    problems.push(
                        "This file is from before workflows, but the site has no editorial \
                         workflow to give its permissions to."
                            .to_owned(),
                    );
                }
            }
        }
        let own = current
            .iter()
            .filter(|(name, _)| name.starts_with(WORKFLOW_PREFIX));
        items.extend(own.map(|(name, item)| (name.clone(), item.clone())));
    }
    let items = &items;
    let mut report = compare(&mut tx, &current, items).await?;
    report.notes.extend(notes);
    report.problems.extend(problems);
    if format == 0 {
        report.problems.push(format!(
            "{EXPORT}.json must say which format the files are in, such as {{\"format\": {FORMAT}}}. \
             Export the files again."
        ));
    } else if format > FORMAT {
        report.problems.push(format!(
            "{EXPORT}.json has a format this version of Rustpal does not know. \
             Update Rustpal, or export the files again."
        ));
    }
    if report.problems.is_empty() && report.has_changes() {
        apply(
            &mut tx,
            content,
            layout,
            modules,
            &current,
            items,
            &mut report,
            secret_key_set,
        )
        .await?;
    }
    if report.problems.is_empty() && confirmed == Some(&report) {
        tx.commit().await?;
        return Ok((report, true));
    }
    tx.rollback().await?;
    Ok((report, false))
}

/// Does to the roles of an old file what the update that added workflows did
/// to the roles of a site. Returns whether anything changed.
fn rewrite_old_permissions(items: &mut Items) -> bool {
    const TRANSITION: &str = "use editorial transition ";
    let mut changed = false;
    for (name, item) in items.iter_mut() {
        if !name.starts_with("role.") {
            continue;
        }
        let Some(list) = item.get("permissions").and_then(Value::as_array) else {
            continue;
        };
        let mut permissions: BTreeSet<String> = list
            .iter()
            .filter_map(|permission| permission.as_str().map(str::to_owned))
            .collect();
        let before = permissions.clone();
        let edits = before.iter().any(|permission| edits_content(permission));
        let publishes = before.contains("publish content");
        let transitions: &[&str] = match (edits, publishes) {
            (true, _) => &["create_draft", "submit", "send_back", "restore"],
            (false, true) => &["create_draft", "send_back"],
            (false, false) => &[],
        };
        permissions.extend(transitions.iter().map(|name| format!("{TRANSITION}{name}")));
        for (old, new) in [
            ("publish content", "publish"),
            ("archive content", "archive"),
        ] {
            if permissions.remove(old) {
                permissions.insert(format!("{TRANSITION}{new}"));
            }
        }
        if permissions != before {
            item["permissions"] = json!(permissions);
            changed = true;
        }
    }
    changed
}

/// Whether this is the permission to create or edit content of a type.
fn edits_content(permission: &str) -> bool {
    let Some(rest) = permission
        .strip_prefix("create ")
        .or_else(|| permission.strip_prefix("edit "))
        .and_then(|rest| rest.strip_suffix(" content"))
    else {
        return false;
    };
    let words: Vec<_> = rest.split(' ').collect();
    let id = |word: &str| {
        !word.is_empty()
            && word
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
    };
    match words[..] {
        [kind] => id(kind),
        [scope, kind] => matches!(scope, "any" | "own") && id(kind),
        _ => false,
    }
}

async fn compare(db: &mut PgConnection, current: &Items, items: &Items) -> Result<Report> {
    let mut report = Report::default();
    for name in REQUIRED {
        if !items.contains_key(name) {
            report.problems.push(format!(
                "{name}.json is missing, so this is not a whole site."
            ));
        }
    }
    for (name, item) in items {
        if !is_known(name) {
            report.problems.push(format!(
                "{name}.json is not something that can be imported."
            ));
        } else if let Some(old) = current.get(name) {
            if old != item {
                let details = details(name, old, item);
                report.changed.push(Change {
                    name: name.clone(),
                    details,
                });
            }
        } else {
            let details = details(name, &Value::Null, item);
            report.added.push(Change {
                name: name.clone(),
                details,
            });
        }
    }
    for name in current.keys().filter(|name| !items.contains_key(*name)) {
        let mut details = Vec::new();
        if let Some(role) = name.strip_prefix("role.") {
            let people = sqlx::query_scalar!(
                r#"SELECT count(*) AS "people!" FROM user_roles WHERE role_id = $1"#,
                role
            )
            .fetch_one(&mut *db)
            .await?;
            details.extend((people > 0).then(|| format!("people who lose it: {people}")));
        }
        for (prefix, kind, what) in [
            ("content_type.", "node", "content"),
            ("vocabulary.", "term", "terms"),
        ] {
            let Some(bundle) = name.strip_prefix(prefix) else {
                continue;
            };
            let left = sqlx::query_scalar!(
                r#"SELECT count(*) AS "left!" FROM entity WHERE entity_type = $1 AND bundle = $2"#,
                kind,
                bundle
            )
            .fetch_one(&mut *db)
            .await?;
            if left > 0 {
                report.problems.push(format!(
                    "{name} is not in the files, but still has {what} ({left}). Delete that first."
                ));
            }
        }
        report.deleted.push(Change {
            name: name.clone(),
            details,
        });
    }
    Ok(report)
}

/// The parts of a change that take something away or let someone do more.
fn details(name: &str, old: &Value, new: &Value) -> Vec<String> {
    let list = |item: &Value, key: &str, name: fn(&Value) -> &Value| -> BTreeSet<String> {
        let items = item[key].as_array().into_iter().flatten();
        items
            .filter_map(|item| name(item).as_str())
            .map(str::to_owned)
            .collect()
    };
    let mut details = Vec::new();
    if name.starts_with("role.") {
        if old["is_admin"] != json!(true) && new["is_admin"] == json!(true) {
            details.push("gains every permission".to_owned());
        }
        let [old, new] = [old, new].map(|item| list(item, "permissions", |item| item));
        details.extend(
            new.difference(&old)
                .map(|permission| format!("gains: {permission}")),
        );
        details.extend(
            old.difference(&new)
                .map(|permission| format!("loses: {permission}")),
        );
    } else if name.starts_with("content_type.") {
        let [old, new] = [old, new].map(|item| list(item, "fields", |field| &field["name"]));
        details.extend(
            old.difference(&new)
                .map(|field| format!("removes the field: {field}")),
        );
    }
    details
}

/// Items that are ready to check and store.
struct Parser<'a> {
    items: &'a Items,
    problems: &'a mut Vec<String>,
}

impl Parser<'_> {
    fn one<T: DeserializeOwned>(&mut self, name: &str) -> Option<T> {
        match serde_json::from_value(self.items.get(name)?.clone()) {
            Ok(item) => Some(item),
            Err(error) => {
                self.problems.push(format!("{name}: {error}"));
                None
            }
        }
    }

    /// All items whose name starts with the prefix. The rest of the name is
    /// their ID.
    fn all<T: DeserializeOwned>(&mut self, prefix: &str) -> Vec<T> {
        let names: Vec<_> = self
            .items
            .keys()
            .filter(|name| name.starts_with(prefix))
            .cloned()
            .collect();
        let mut parsed = Vec::new();
        for name in names {
            if self.items[&name]["id"].as_str() != name.strip_prefix(prefix) {
                self.problems
                    .push(format!("{name}: the ID and the file name are different."));
            }
            parsed.extend(self.one(&name));
        }
        parsed
    }
}

#[allow(clippy::too_many_arguments)]
async fn apply(
    db: &mut PgConnection,
    content: &Content,
    layout: &Layout,
    modules: &Modules,
    current: &Items,
    items: &Items,
    report: &mut Report,
    secret_key_set: bool,
) -> Result<()> {
    let had_administrator = has_administrator(db).await?;
    let written: BTreeSet<String> = report
        .added
        .iter()
        .chain(&report.changed)
        .map(|change| change.name.clone())
        .collect();

    // Terms can only be created once their vocabulary exists.
    let vocabularies: Vec<Vocabulary> = Parser {
        items,
        problems: &mut report.problems,
    }
    .all("vocabulary.");
    for vocabulary in &vocabularies {
        let name = format!("vocabulary.{}", vocabulary.id);
        match vocabulary.check() {
            Ok(()) if written.contains(&name) => config::put(db, &name, &items[&name]).await?,
            Ok(()) => {}
            Err(error) => report.problems.push(format!("{name}: {error}")),
        }
    }
    if !report.problems.is_empty() {
        return Ok(());
    }

    let mut known = KnownLayout::default();
    let mut items = resolve(db, items, &mut known, report).await?;
    let mut parser = Parser {
        items: &items,
        problems: &mut report.problems,
    };
    let types: Vec<ContentType> = parser.all("content_type.");
    let workflows: Vec<Workflow> = parser.all(WORKFLOW_PREFIX);
    let styles: Vec<ImageStyle> = parser.all(IMAGE_STYLE_PREFIX);
    let views: Vec<View> = parser.all("view.");
    let menus: Vec<Menu> = parser.all("menu.");
    let blocks: Option<Vec<Block>> = parser.one("blocks");
    let site: Option<Site> = parser.one("site");
    let accounts: Option<AccountSettings> = parser.one("accounts");
    let site_definition = SiteDefinition {
        types: types.clone(),
        vocabularies: vocabularies.clone(),
        workflows: workflows.clone(),
    };
    let permissions = modules.permissions(&site_definition)?;

    let problems = &mut report.problems;
    let mut add_errors = |name: String, errors: BTreeMap<String, String>| {
        problems.extend(errors.into_values().map(|error| format!("{name}: {error}")));
    };
    let style_ids: Vec<String> = styles.iter().map(|style| style.id.clone()).collect();
    for style in &styles {
        if let Err(EntityError::Invalid(errors)) = style.check() {
            add_errors(format!("image_style.{}", style.id), errors);
        }
    }
    for workflow in &workflows {
        if let Err(EntityError::Invalid(errors)) = workflow.check() {
            add_errors(format!("workflow.{}", workflow.id), errors);
        }
    }
    let workflow_ids: Vec<String> = workflows
        .iter()
        .map(|workflow| workflow.id.clone())
        .collect();
    let before = content.types().await?;
    for content_type in &types {
        let old = before.iter().find(|old| old.id == content_type.id);
        let result = content_type
            .check(&TypeContext {
                field_types: &content.field_types,
                vocabularies: &vocabularies,
                types: &types,
                image_styles: &style_ids,
                workflows: &workflow_ids,
            })
            .and_then(|()| old.map_or(Ok(()), |old| old.check_change(content_type)));
        match result {
            Ok(()) => {}
            Err(EntityError::Invalid(errors)) => {
                add_errors(format!("content_type.{}", content_type.id), errors);
            }
            Err(error) => return Err(error.into()),
        }
    }
    for content_type in &types {
        let name = format!("content_type.{}", content_type.id);
        if let Some(error) = states_in_use(db, content_type, &workflows).await? {
            add_errors(name, BTreeMap::from([("workflow".to_owned(), error)]));
        }
    }
    // Versions keep what their state said when they were saved, so the flags
    // of a state that content is in cannot change by importing.
    let current_workflows = content.workflows().await?;
    for workflow in &workflows {
        let Some(old) = current_workflows.iter().find(|old| old.id == workflow.id) else {
            continue;
        };
        let staying: Vec<String> = types
            .iter()
            .filter(|new| new.workflow.as_deref() == Some(workflow.id.as_str()))
            .filter(|new| {
                before
                    .iter()
                    .any(|old| old.id == new.id && old.workflow == new.workflow)
            })
            .map(|new| new.id.clone())
            .collect();
        match check_used_states(db, &staying, old, workflow).await {
            Ok(()) => {}
            Err(EntityError::Invalid(errors)) => {
                add_errors(format!("workflow.{}", workflow.id), errors);
            }
            Err(error) => return Err(error.into()),
        }
    }
    let reserved_paths = modules.reserved_paths()?;
    let known_content = KnownContent {
        field_types: &content.field_types,
        types: &types,
        terms: &known.terms,
        // From the modules, and not from `content`, which the caller could have
        // made without them.
        reserved_paths: &reserved_paths,
    };
    for view in &views {
        add_errors(
            format!("view.{}", view.id),
            view.errors(&known_content, &permissions),
        );
    }
    known.views = views.iter().map(|view| view.id.clone()).collect();
    known.menus = menus.iter().map(|menu| menu.id.clone()).collect();
    for menu in &menus {
        add_errors(format!("menu.{}", menu.id), menu.errors(&known));
    }
    if let Some(mut blocks) = blocks {
        add_errors("blocks".into(), layout.check_blocks(&mut blocks, &known));

        // The check also cleaned them.
        items.insert("blocks".into(), json!(blocks));
    }
    if let Some(site) = &site {
        add_errors("site".into(), site.errors(&known));
        add_errors("site".into(), site.unknown_themes(layout.themes()));
    }
    if let Some(accounts) = &accounts {
        let errors = accounts.errors(content, &types);
        let valid = errors.is_empty();
        add_errors("accounts".into(), errors);
        // People's saved values depend on the type of each profile field.
        if valid
            && let Err(EntityError::Invalid(errors)) =
                content.account_settings().await?.check_change(accounts)
        {
            add_errors("accounts".into(), errors);
        }
    }
    // Answers to a field that the file leaves out are deleted, so that a field
    // added later under the same ID cannot show an answer of another type.
    let mut forgotten = Vec::new();
    if let Some(accounts) = &accounts {
        let old = content.account_settings().await?;
        forgotten = rustpal_entity::removed_fields(&old, accounts);
        let answers = rustpal_entity::answers_to(db, &forgotten).await?;
        // Answers that an older removal left behind, under an ID that is new.
        forgotten.extend(rustpal_entity::added_fields(&old, accounts));
        for field in old
            .fields
            .iter()
            .filter(|field| answers.contains_key(&field.name))
        {
            report.notes.push(format!(
                "accounts: deletes the answers of {} {} to {}",
                answers[&field.name],
                if answers[&field.name] == 1 {
                    "person"
                } else {
                    "people"
                },
                field.label
            ));
        }
    }
    let roles = read_roles(&items, &permissions, problems)?;
    if let Some(blocks) = items
        .get("blocks")
        .and_then(|blocks| serde_json::from_value::<Vec<Block>>(blocks.clone()).ok())
    {
        let type_ids: Vec<&str> = types.iter().map(|kind| kind.id.as_str()).collect();
        let role_ids: Vec<&str> = roles.iter().map(|role| role.id().as_str()).collect();
        let wrong = Layout::unknown_visibility(&blocks, &type_ids, &role_ids);
        problems.extend(wrong.into_values().map(|error| format!("blocks: {error}")));
    }
    if let Some(accounts) = &accounts {
        for id in &accounts.two_factor_roles {
            if RoleId::new(id.as_str())
                .ok()
                .is_none_or(|id| roles.get(&id).is_none())
            {
                problems.push(format!("accounts: two-factor role `{id}` does not exist"));
            }
        }
        // Without the key nobody could finish the second step, so a file
        // cannot add roles that need it.
        let before: Vec<String> = current
            .get("accounts")
            .and_then(|own| serde_json::from_value(own["two_factor_roles"].clone()).ok())
            .unwrap_or_default();
        let added = accounts
            .two_factor_roles
            .iter()
            .any(|role| !before.contains(role));
        if added && !secret_key_set {
            problems.push(
                "accounts: two-factor login needs SECRET_KEY, which this site does not have"
                    .to_owned(),
            );
        }
    }
    if !report.problems.is_empty() {
        return Ok(());
    }

    for name in written.iter().filter(|name| !name.starts_with("role.")) {
        config::put(db, name, &items[name]).await?;
    }
    for change in report
        .deleted
        .iter()
        .filter(|change| !change.name.starts_with("role."))
    {
        config::delete(db, &change.name).await?;
    }
    roles.store(db).await?;
    rustpal_entity::delete_answers(db, &forgotten).await?;
    for content_type in &types {
        if written.contains(&format!("content_type.{}", content_type.id)) {
            index_references(db, content_type, None).await?;
        }
        // A new workflow decides which versions are published. Changes to the
        // workflow itself are refused above when they would change that.
        let old = before.iter().find(|old| old.id == content_type.id);
        if old.is_some_and(|old| old.workflow == content_type.workflow) {
            continue;
        }
        let published = match &content_type.workflow {
            Some(id) => workflows
                .iter()
                .find(|workflow| workflow.id == *id)
                .map(|workflow| {
                    let published = workflow.states.iter().filter(|state| state.published);
                    published.map(|state| state.id.clone()).collect()
                })
                .unwrap_or_default(),
            None => vec!["published".to_owned()],
        };
        set_published(db, std::slice::from_ref(&content_type.id), &published).await?;
    }
    store_paths(db, &views, &mut report.problems).await?;
    if had_administrator && !has_administrator(db).await? {
        report
            .problems
            .push("Nobody would be an administrator any more.".into());
    }

    // Types, vocabularies and the search language decide what is searchable.
    rustpal_entity::enqueue_reindex(db).await?;
    let names = current.keys().chain(items.keys());
    let mut tags: Vec<_> = names.map(|name| name.replacen('.', ":", 1)).collect();
    tags.push(NODE_LIST_TAG.to_owned());
    rustpal_cache::invalidate(db, &tags).await?;
    Ok(())
}

/// Whether versions of the content type's content are in states that its
/// workflow, or having none, does not have.
async fn states_in_use(
    db: &mut PgConnection,
    content_type: &ContentType,
    workflows: &[Workflow],
) -> Result<Option<String>> {
    let known: Vec<String> = match &content_type.workflow {
        Some(id) => match workflows.iter().find(|workflow| workflow.id == *id) {
            Some(workflow) => workflow
                .states
                .iter()
                .map(|state| state.id.clone())
                .collect(),
            // Reported as an unknown workflow.
            None => return Ok(None),
        },
        None => vec!["draft".to_owned(), "published".to_owned()],
    };
    let used = sqlx::query_scalar!(
        r#"SELECT DISTINCT state FROM revision_translation
        JOIN revision ON revision.id = revision_id
        JOIN entity ON entity.id = entity_id
        WHERE entity_type = 'node' AND bundle = $1 AND NOT state = ANY($2) ORDER BY state"#,
        content_type.id,
        &known
    )
    .fetch_all(db)
    .await?;
    Ok((!used.is_empty()).then(|| {
        format!(
            "Versions of this content are in states that its workflow does not have: {}.",
            used.join(", ")
        )
    }))
}

/// Replaces references with the IDs on this site, and creates missing terms.
async fn resolve(
    db: &mut PgConnection,
    items: &Items,
    known: &mut KnownLayout,
    report: &mut Report,
) -> Result<Items> {
    let mut uuids = BTreeSet::new();
    let mut terms = BTreeSet::new();
    for item in items.values() {
        replace_references(&mut item.clone(), &mut |_, reference| {
            match (reference.as_str(), term_name(reference)) {
                (Some(uuid), _) => drop(uuids.insert(uuid.to_owned())),
                (None, Some(term)) => drop(terms.insert(term)),
                (None, None) => {}
            }
            Some(reference.clone())
        });
    }

    let uuids: Vec<_> = uuids.into_iter().collect();
    let rows = sqlx::query!(
        r#"SELECT id, uuid::text AS "uuid!", entity_type FROM entity WHERE uuid::text = ANY($1)"#,
        &uuids
    )
    .fetch_all(&mut *db)
    .await?;
    let found: HashMap<_, _> = rows
        .into_iter()
        .map(|row| (row.uuid, (row.id, row.entity_type)))
        .collect();

    let mut term_ids = HashMap::new();
    for (vocabulary, name) in terms {
        let id = sqlx::query_scalar!(
            "SELECT entity.id FROM entity
            JOIN revision_translation ON revision_id = current_revision AND langcode = $1
            WHERE entity_type = 'term' AND bundle = $2 AND lower(title) = lower($3)",
            LANGCODE,
            vocabulary,
            name
        )
        .fetch_optional(&mut *db)
        .await?;
        let id = match id {
            Some(id) => EntityId(id),
            None => match insert_term(db, &vocabulary, &name).await {
                Ok(id) => {
                    report
                        .notes
                        .push(format!("creates the term {name} in {vocabulary}"));
                    id
                }
                Err(EntityError::Invalid(_) | EntityError::NotFound) => {
                    let problem = format!("The term {name} cannot be added to {vocabulary}.");
                    report.problems.push(problem);
                    continue;
                }
                Err(error) => return Err(error.into()),
            },
        };
        known.terms.push(id);
        term_ids.insert((vocabulary, name), id);
    }

    let mut items = items.clone();
    for (name, item) in &mut items {
        replace_references(item, &mut |kind, reference| {
            let expected = match kind {
                Kind::Term | Kind::FilterTerm => {
                    return term_ids.get(&term_name(reference)?).map(|id| json!(id));
                }
                Kind::Node => "node",
                Kind::Image => "media",
            };
            let found = reference.as_str().and_then(|uuid| found.get(uuid));
            let Some((id, _)) = found.filter(|(_, entity_type)| entity_type == expected) else {
                let what = if kind == Kind::Image {
                    "an image"
                } else {
                    "a link to content"
                };
                report.notes.push(format!(
                    "{name}: leaves out {what} that is not on this site"
                ));
                return None;
            };
            if kind == Kind::Image {
                return Some(json!(id.to_string()));
            }
            known.nodes.push(EntityId(*id));
            Some(json!(id))
        });
    }
    Ok(items)
}

fn term_name(reference: &Value) -> Option<(String, String)> {
    let part = |key: &str| Some(reference[key].as_str()?.to_owned());
    Some((part("vocabulary")?, part("name")?))
}

fn read_roles(
    items: &Items,
    permissions: &PermissionRegistry,
    problems: &mut Vec<String>,
) -> Result<Roles> {
    let mut roles = Roles::default();
    let names: Vec<_> = items
        .keys()
        .filter(|name| name.starts_with("role."))
        .collect();
    for name in names {
        let Some(item) = (Parser { items, problems }).one::<RoleItem>(name) else {
            continue;
        };
        let result = RoleId::new(name.trim_start_matches("role.")).and_then(|id| {
            if item.is_admin {
                return roles.add(Role::administrator(id, item.label)?);
            }
            if !id.is_built_in() {
                roles.add(Role::new(id.clone(), item.label))?;
            }
            for permission in item.permissions {
                roles.grant(&id, &PermissionId::from(permission), permissions)?;
            }
            Ok(())
        });
        if let Err(error) = result {
            problems.push(format!("{name}: {error}"));
        }
    }
    Ok(roles)
}

async fn store_paths(
    db: &mut PgConnection,
    views: &[View],
    problems: &mut Vec<String>,
) -> Result<()> {
    // All at once, so that two views can swap paths.
    sqlx::query!("DELETE FROM path_alias WHERE view IS NOT NULL")
        .execute(&mut *db)
        .await?;
    for view in views {
        let added = sqlx::query!(
            "INSERT INTO path_alias (alias, view) VALUES ($1, $2) ON CONFLICT (alias) DO NOTHING",
            view.path,
            view.id
        )
        .execute(&mut *db)
        .await?;
        if added.rows_affected() == 0 {
            problems.push(format!(
                "view.{}: something else uses {}.",
                view.id, view.path
            ));
        }
    }
    Ok(())
}

async fn has_administrator(db: &mut PgConnection) -> Result<bool> {
    let exists = sqlx::query_scalar!(
        r#"SELECT EXISTS (
            SELECT FROM users
            JOIN user_roles ON user_id = users.id
            JOIN roles ON roles.id = role_id
            WHERE active AND is_admin
        ) AS "exists!""#
    )
    .fetch_one(db)
    .await?;
    Ok(exists)
}
