use std::collections::{BTreeMap, HashMap};

use rustpal_auth::{Grants, PermissionId, Roles};
use rustpal_entity::{ContentType, LANGCODE};
use rustpal_layout::Site;
use rustpal_views::View;
use serde_json::{Value, json};
use sqlx::PgConnection;

use crate::{
    Result,
    references::{Kind, replace_references},
};

/// Pieces of configuration by name, such as `view.news`.
pub type Items = BTreeMap<String, Value>;

/// The setup of a site, without anything that only means something there.
#[derive(Debug, Default)]
pub struct Snapshot {
    pub items: Items,
    /// What has to be fixed before the items can be used elsewhere.
    pub problems: Vec<String>,
}

/// The name of the item that says which version of the format a file is in.
pub(crate) const EXPORT: &str = "export";

/// The format that exports are written in now. Files without a version are
/// from before image styles were exported, so they are version 1.
///
/// Raise this when a new kind of configuration is exported, and make files with
/// an older version leave that kind alone.
pub(crate) const FORMAT: u64 = 2;

/// Whether this is the name of something that can be moved between sites.
pub(crate) fn is_known(name: &str) -> bool {
    let prefixes = [
        "content_type.",
        "image_style.",
        "menu.",
        "role.",
        "view.",
        "vocabulary.",
        "workflow.",
    ];
    matches!(name, "accounts" | "blocks" | "export" | "site")
        || prefixes.iter().any(|prefix| name.starts_with(prefix))
}

/// Fills in settings that did not exist yet when the item was saved, so that
/// they do not look like a difference.
pub(crate) fn fill_defaults(name: &str, item: &mut Value) {
    if name.starts_with("content_type.")
        && let Ok(content_type) = serde_json::from_value::<ContentType>(item.clone())
    {
        *item = json!(content_type);
    }
    if name.starts_with("view.")
        && let Ok(view) = serde_json::from_value::<View>(item.clone())
    {
        *item = json!(view);
    }
    if name == "site"
        && let Ok(site) = serde_json::from_value::<Site>(item.clone())
    {
        *item = json!(site);
    }
}

impl Snapshot {
    pub async fn take(db: &mut PgConnection) -> Result<Self> {
        let rows = sqlx::query!("SELECT name, data FROM config")
            .fetch_all(&mut *db)
            .await?;
        let mut items: Items = rows
            .into_iter()
            .filter(|row| is_known(&row.name))
            .map(|row| (row.name, row.data))
            .collect();

        for (name, item) in &mut items {
            fill_defaults(name, item);
        }

        // Finds out what is referred to, without changing anything.
        let mut ids = Vec::new();
        for item in items.values() {
            replace_references(&mut item.clone(), &mut |_, id| {
                ids.extend(local_id(id));
                Some(id.clone())
            });
        }
        let found = sqlx::query!(
            r#"SELECT entity.id, uuid::text AS "uuid!", entity_type, bundle, title
            FROM entity JOIN revision_translation ON revision_id = current_revision
            WHERE entity.id = ANY($1) AND langcode = $2"#,
            &ids,
            LANGCODE
        )
        .fetch_all(&mut *db)
        .await?;
        let found: HashMap<_, _> = found.into_iter().map(|row| (row.id, row)).collect();

        let mut problems = Vec::new();
        for (name, item) in &mut items {
            replace_references(item, &mut |kind, id| {
                let row = local_id(id).and_then(|id| found.get(&id));
                let expected = match kind {
                    Kind::Node => "node",
                    Kind::Term | Kind::FilterTerm => "term",
                    Kind::Image => "media",
                };
                match row.filter(|row| row.entity_type == expected) {
                    Some(row) if expected == "term" => {
                        Some(json!({ "vocabulary": row.bundle, "name": row.title }))
                    }
                    Some(row) => Some(json!(row.uuid)),
                    None if kind == Kind::FilterTerm => {
                        problems.push(format!("{name} filters by a term that was deleted."));
                        Some(Value::Null)
                    }
                    None => None,
                }
            });
        }

        for role in Roles::load(db).await?.iter() {
            let permissions: Vec<_> = match role.grants() {
                Grants::All => vec![],
                Grants::Only(permissions) => permissions.iter().map(PermissionId::as_str).collect(),
            };
            let item = json!({
                "label": role.label(),
                "is_admin": *role.grants() == Grants::All,
                "permissions": permissions,
            });
            items.insert(format!("role.{}", role.id()), item);
        }
        items.insert(EXPORT.to_owned(), json!({ "format": FORMAT }));
        Ok(Self { items, problems })
    }
}

/// Images are found in text, so their IDs are text too.
fn local_id(id: &Value) -> Option<i64> {
    id.as_i64().or_else(|| id.as_str()?.parse().ok())
}
