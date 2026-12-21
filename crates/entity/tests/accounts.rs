#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;

use rustpal_core::FieldValue;
use rustpal_entity::{AccountSettings, Content, Error, FieldDefinition, Registration};
use sqlx::PgPool;

fn field(name: &str, field_type: &str, required: bool) -> FieldDefinition {
    FieldDefinition {
        name: name.into(),
        label: name.into(),
        field_type: field_type.into(),
        required,
        multiple: false,
        vocabulary: None,
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn new_sites_only_let_administrators_add_people(db: PgPool) {
    let content = Content::new(db).unwrap();
    let settings = content.account_settings().await.unwrap();
    assert_eq!(settings.registration, Registration::AdminsOnly);
    assert!(settings.fields.is_empty());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn settings_are_saved_and_changes_to_old_versions_are_refused(db: PgPool) {
    let content = Content::new(db).unwrap();
    let original = content.account_settings().await.unwrap();
    let changed = AccountSettings {
        registration: Registration::VisitorsWithApproval,
        fields: vec![field("bio", "long_text", false)],
    };
    content
        .save_account_settings(&original, &changed)
        .await
        .unwrap();
    assert_eq!(content.account_settings().await.unwrap(), changed);
    let result = content.save_account_settings(&original, &changed).await;
    assert!(matches!(result, Err(Error::Conflict)));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn only_simple_field_types_are_allowed_for_profiles(db: PgPool) {
    let content = Content::new(db).unwrap();
    let original = content.account_settings().await.unwrap();
    let changed = AccountSettings {
        registration: Registration::Visitors,
        fields: vec![
            field("bio", "text", false),
            field("photo", "media", false),
            field("bio", "boolean", false),
        ],
    };
    let Err(Error::Invalid(errors)) = content.save_account_settings(&original, &changed).await
    else {
        panic!("saved");
    };
    assert!(errors.contains_key("fields.1.field_type"));
    assert!(errors.contains_key("fields.2.name"));
    assert_eq!(content.account_settings().await.unwrap(), original);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn profile_values_are_checked_against_the_fields(db: PgPool) {
    let content = Content::new(db).unwrap();
    let settings = AccountSettings {
        registration: Registration::Visitors,
        fields: vec![field("bio", "text", true), field("age", "integer", false)],
    };
    let profile = settings.profile_type();
    let mut values = BTreeMap::new();
    let errors = profile.check_fields(&values, &content.field_types);
    assert_eq!(errors.keys().collect::<Vec<_>>(), ["fields.bio"]);

    values.insert("bio".to_owned(), vec![FieldValue::Text("Hi".into())]);
    values.insert("age".to_owned(), vec![FieldValue::Text("old".into())]);
    values.insert("other".to_owned(), vec![FieldValue::Text("x".into())]);
    let errors = profile.check_fields(&values, &content.field_types);
    assert_eq!(
        errors.keys().collect::<Vec<_>>(),
        ["fields.age", "fields.other"]
    );
}
