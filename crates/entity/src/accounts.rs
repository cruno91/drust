//! Settings for people's accounts.

use std::collections::BTreeMap;

use rustpal_cache::invalidate;
use serde::{Deserialize, Serialize};

use crate::{Content, ContentType, Error, FieldDefinition, Result, TypeContext, config};

const CONFIG: &str = "accounts";

/// Profile fields can only hold these kinds of values for now.
const PROFILE_FIELD_TYPES: [&str; 4] = ["text", "long_text", "integer", "boolean"];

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
    /// database, so that importing can use it too.
    pub fn errors(&self, content: &Content) -> BTreeMap<String, String> {
        let mut errors = match self.profile_type().check(&TypeContext {
            field_types: &content.field_types,
            vocabularies: &[],
            types: &[],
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
                    "Profile fields can be text, long text, whole numbers or yes/no.".into(),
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
        let errors = changed.errors(self);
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
}
