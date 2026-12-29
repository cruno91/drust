//! Settings for people's accounts.

use std::collections::BTreeMap;

use rustpal_auth::{Account, AccountPermissions, UserId};
use rustpal_cache::invalidate;
use rustpal_core::{ContentEvent, ContentEventKind, EntityId, FieldValue};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;

use crate::{
    Content, ContentType, Error, FieldDefinition, Fields, Operation, Result, TypeContext, config,
    field_types::CONTENT,
};

const CONFIG: &str = "accounts";

/// The field types that a profile can have. Terms need a vocabulary and
/// images and files need the media library, which a profile has no use for;
/// formatted text could hold images too.
pub const PROFILE_FIELD_TYPES: [&str; 11] = [
    "text",
    "long_text",
    "integer",
    "boolean",
    "date",
    "date_time",
    "link",
    "list",
    "email",
    "decimal",
    CONTENT,
];

/// Who can create an account.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Registration {
    /// Only administrators add people.
    #[default]
    AdminsOnly,
    /// Visitors register and can log in once they confirm their email address.
    Visitors,
    /// As `Visitors`, but an administrator also has to approve each account.
    VisitorsWithApproval,
}

/// How accounts work on this site.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountSettings {
    pub registration: Registration,
    /// The IDs of roles. People with one of these must log in with a second step, and are
    /// sent to set it up until they have.
    #[serde(default)]
    pub two_factor_roles: Vec<String>,
    /// What people can say about themselves.
    pub fields: Vec<FieldDefinition>,
}

impl AccountSettings {
    /// The tag to invalidate when these change.
    pub const CACHE_TAG: &'static str = "accounts";

    /// The content type that the profile fields are checked against.
    pub fn profile_type(&self) -> ContentType {
        ContentType {
            preview_url: None,
            id: "account".into(),
            label: "Account".into(),
            workflow: None,
            fields: self.fields.clone(),
            ..Default::default()
        }
    }

    /// Values that people saved depend on the type of their field, so that
    /// cannot change, as for content types. A field with another ID is another
    /// field, so the form keeps the ID of a saved field fixed too.
    pub fn check_change(&self, changed: &Self) -> Result<()> {
        self.profile_type().check_change(&changed.profile_type())
    }

    /// What is wrong with the settings, by form field. Does not need the
    /// database, so that importing can use it too. `types` are the content
    /// types that the site will have, for content references.
    pub fn errors(&self, content: &Content, types: &[ContentType]) -> BTreeMap<String, String> {
        let mut errors = match self.profile_type().check(&TypeContext {
            field_types: &content.field_types,
            vocabularies: &[],
            types,
            image_styles: &[],
            workflows: &[],
        }) {
            Ok(()) => BTreeMap::new(),
            Err(Error::Invalid(errors)) => errors,
            Err(_) => BTreeMap::new(),
        };
        for (index, field) in self.fields.iter().enumerate() {
            if !PROFILE_FIELD_TYPES.contains(&field.field_type.as_str()) {
                errors.insert(
                    format!("fields.{index}.field_type"),
                    "Choose a type that a profile can have.".into(),
                );
            }
        }
        errors
    }
}

impl Content {
    /// How many pieces of content a person owns, which is what deleting their
    /// account could delete.
    pub async fn owned_content(&self, owner: UserId) -> Result<i64> {
        Ok(sqlx::query_scalar!(
            r#"SELECT count(*) AS "count!" FROM entity
            WHERE entity_type = 'node' AND owner_id = $1"#,
            owner.0
        )
        .fetch_one(&self.db)
        .await?)
    }

    /// Deletes the content that a person owns, with all its revisions, tells
    /// the caches, and queues a `Deleted` event for each, as `delete_as` does
    /// for one. Takes the connection of the transaction that also deletes the
    /// account, so that either both happen or neither. `actor` is whoever
    /// deletes the account. Media is left alone: its files are not this
    /// crate's to delete.
    pub async fn delete_owned_content(
        &self,
        db: &mut PgConnection,
        owner: UserId,
        actor: Option<UserId>,
    ) -> Result<()> {
        let rows = sqlx::query!(
            r#"DELETE FROM entity WHERE entity_type = 'node' AND owner_id = $1
            RETURNING id, bundle, uuid::text AS "uuid!""#,
            owner.0
        )
        .fetch_all(&mut *db)
        .await?;
        let mut tags: Vec<String> = rows.iter().map(|row| format!("node:{}", row.id)).collect();
        tags.push(crate::NODE_LIST_TAG.to_owned());
        invalidate(&mut *db, &tags).await?;
        for row in rows {
            let event = ContentEvent::now(
                ContentEventKind::Deleted,
                EntityId(row.id),
                row.uuid,
                row.bundle,
                None,
                true,
                actor.map(|actor| actor.0),
            );
            crate::content::emit(&mut *db, &event).await?;
        }
        Ok(())
    }

    /// The account settings. Sites that never saved any use the defaults.
    pub async fn account_settings(&self) -> Result<AccountSettings> {
        Ok(config::get(&self.db, CONFIG).await?.unwrap_or_default())
    }

    /// How many people have filled in each of the fields, for those that
    /// somebody has.
    pub async fn profile_answers(&self) -> Result<BTreeMap<String, i64>> {
        let mut db = self.db.acquire().await?;
        let names: Vec<String> = self
            .account_settings()
            .await?
            .fields
            .into_iter()
            .map(|field| field.name)
            .collect();
        answers_to(&mut db, &names).await
    }

    /// Changes the settings. `original` is the version that was edited.
    /// Fields that are no longer there lose everybody's answers, so that a
    /// field added later under the same ID starts empty and cannot show an
    /// answer of another type. If anyone has answered such a field, `remove`
    /// has to name it, which is the confirmation that the form asks for.
    pub async fn save_account_settings(
        &self,
        original: &AccountSettings,
        changed: &AccountSettings,
        remove: &[String],
    ) -> Result<()> {
        let errors = changed.errors(self, &self.types().await?);
        if !errors.is_empty() {
            return Err(Error::Invalid(errors));
        }
        // What is saved decides, not what the form started from.
        self.account_settings().await?.check_change(changed)?;
        let mut tx = self.db.begin().await?;
        match config::update(&mut tx, CONFIG, original, changed).await {
            Ok(()) => {}
            // Importing can leave the settings out. They are the defaults then.
            Err(Error::NotFound) if *original == AccountSettings::default() => {
                config::create(&mut tx, CONFIG, changed).await?;
            }
            Err(error) => return Err(error),
        }
        let gone = removed_fields(original, changed);
        let answers = answers_to(&mut tx, &gone).await?;
        for field in original
            .fields
            .iter()
            .filter(|field| answers.contains_key(&field.name))
        {
            if !remove.contains(&field.name) {
                return Err(Error::invalid(
                    "form",
                    format!(
                        "People have filled in {}. Confirm that their answers are deleted.",
                        field.label
                    ),
                ));
            }
        }
        // Answers left by a field that was removed before answers were deleted
        // with it must not come back under a new field with the same ID.
        let fresh = added_fields(original, changed);
        delete_answers(&mut tx, &[gone, fresh].concat()).await?;
        invalidate(&mut tx, &[AccountSettings::CACHE_TAG.to_owned()]).await?;
        tx.commit().await?;
        Ok(())
    }

    /// What is wrong with the values of a profile, by `fields.<name>`: the
    /// same checks as for content, including that referenced content exists, is
    /// of an allowed type and can be viewed by whoever chooses it. `saved` is
    /// the profile as it is now. It may refer to content that this person cannot
    /// view, because an administrator chose it, and keeps those references.
    pub async fn profile_errors(
        &self,
        settings: &AccountSettings,
        fields: &Fields,
        saved: &Fields,
        account: &Account,
        permissions: &AccountPermissions,
    ) -> Result<BTreeMap<String, String>> {
        let profile = settings.profile_type();
        let mut errors = profile.check_fields(fields, &self.field_types, None);
        let references = self.references(fields).await?;
        // Like content forms, a reference that is new is checked for view
        // access first, with one answer for missing and hidden content. Type
        // and existence say which IDs exist, so only those that the person
        // can view get to that.
        let is_new = |field: &FieldDefinition, value: &FieldValue| {
            field.field_type == CONTENT
                && !saved
                    .get(&field.name)
                    .is_some_and(|before| before.contains(value))
        };
        let asked: Vec<i64> = profile
            .fields
            .iter()
            .flat_map(|field| {
                fields
                    .get(&field.name)
                    .into_iter()
                    .flatten()
                    .filter(|value| is_new(field, value))
            })
            .filter_map(|value| match value {
                FieldValue::Ref(EntityId(id)) => Some(*id),
                _ => None,
            })
            .collect();
        let found = self.load_many(&asked).await?;
        let viewable = |id: i64| {
            found.iter().any(|other| {
                other.id == Some(EntityId(id))
                    && other
                        .access(Operation::View, account, permissions)
                        .is_allowed()
            })
        };
        for field in &profile.fields {
            let key = format!("fields.{}", field.name);
            for value in fields.get(&field.name).into_iter().flatten() {
                if errors.contains_key(&key) {
                    break;
                }
                let message = match value {
                    FieldValue::Ref(EntityId(id)) if is_new(field, value) && !viewable(*id) => {
                        "Choose content that you can view."
                    }
                    _ if references.is_wrong_type(field, value) => {
                        "Choose content of an allowed type."
                    }
                    _ if !references.allow(field, value) => {
                        "This no longer exists. Choose another."
                    }
                    _ => continue,
                };
                errors.insert(key.clone(), message.into());
            }
        }
        Ok(errors)
    }
}

/// The IDs of the fields that `changed` no longer has.
pub fn removed_fields(before: &AccountSettings, changed: &AccountSettings) -> Vec<String> {
    before
        .fields
        .iter()
        .filter(|field| !changed.fields.iter().any(|other| other.name == field.name))
        .map(|field| field.name.clone())
        .collect()
}

/// The IDs of the fields that `changed` has and `before` did not.
pub fn added_fields(before: &AccountSettings, changed: &AccountSettings) -> Vec<String> {
    removed_fields(changed, before)
}

/// How many people have answered each of the fields, leaving out those that
/// nobody has.
pub async fn answers_to(db: &mut PgConnection, names: &[String]) -> Result<BTreeMap<String, i64>> {
    let rows = sqlx::query!(
        r#"SELECT key AS "key!", count(*) AS "count!" FROM users, jsonb_object_keys(fields) AS key
        WHERE key = ANY($1) GROUP BY key"#,
        names
    )
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(|row| (row.key, row.count)).collect())
}

/// Deletes everybody's answers to the fields.
pub async fn delete_answers(db: &mut PgConnection, names: &[String]) -> Result<()> {
    sqlx::query!(
        "UPDATE users SET fields = fields - $1::text[] WHERE fields ?| $1",
        names
    )
    .execute(db)
    .await?;
    Ok(())
}
