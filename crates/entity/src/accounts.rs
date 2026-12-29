//! Settings for people's accounts.

use std::collections::BTreeMap;

use rustpal_auth::{Account, AccountPermissions};
use rustpal_cache::invalidate;
use rustpal_core::{EntityId, FieldValue};
use serde::{Deserialize, Serialize};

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
            id: "account".into(),
            label: "Account".into(),
            workflow: None,
            fields: self.fields.clone(),
        }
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
    /// The account settings. Sites that never saved any use the defaults.
    pub async fn account_settings(&self) -> Result<AccountSettings> {
        Ok(config::get(&self.db, CONFIG).await?.unwrap_or_default())
    }

    /// Changes the settings. `original` is the version that was edited.
    pub async fn save_account_settings(
        &self,
        original: &AccountSettings,
        changed: &AccountSettings,
    ) -> Result<()> {
        let errors = changed.errors(self, &self.types().await?);
        if !errors.is_empty() {
            return Err(Error::Invalid(errors));
        }
        let mut tx = self.db.begin().await?;
        match config::update(&mut tx, CONFIG, original, changed).await {
            Ok(()) => {}
            // Importing can leave the settings out. They are the defaults then.
            Err(Error::NotFound) if *original == AccountSettings::default() => {
                config::create(&mut tx, CONFIG, changed).await?;
            }
            Err(error) => return Err(error),
        }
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
        let mut asked = Vec::new();
        for field in &profile.fields {
            let values = fields.get(&field.name).into_iter().flatten();
            let key = format!("fields.{}", field.name);
            if errors.contains_key(&key) {
                continue;
            }
            for value in values {
                if !references.allow(field, value) {
                    let message = if references.is_wrong_type(field, value) {
                        "Choose content of an allowed type."
                    } else {
                        "This no longer exists. Choose another."
                    };
                    errors.insert(key.clone(), message.into());
                } else if field.field_type == CONTENT
                    && let FieldValue::Ref(EntityId(id)) = value
                    && !saved
                        .get(&field.name)
                        .is_some_and(|before| before.contains(value))
                {
                    asked.push((key.clone(), *id));
                }
            }
        }
        let found = self
            .load_many(&asked.iter().map(|(_, id)| *id).collect::<Vec<_>>())
            .await?;
        for (key, id) in asked {
            let viewable = found.iter().any(|other| {
                other.id == Some(EntityId(id))
                    && other
                        .access(Operation::View, account, permissions)
                        .is_allowed()
            });
            if !viewable {
                errors
                    .entry(key)
                    .or_insert_with(|| "Choose content that you can view.".into());
            }
        }
        Ok(errors)
    }
}
