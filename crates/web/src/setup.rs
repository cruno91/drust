use rustpal_auth::{PermissionRegistry, Role, RoleId, Roles, User};
use rustpal_entity::{
    ACCESS_CONTENT, Content, ContentType, FieldDefinition, Vocabulary, permissions,
};
use sqlx::PgPool;

use crate::Result;

/// Creates an administrator. The first time, it also creates the administrator
/// role and some content types, and lets everyone view published content.
pub async fn setup(db: &PgPool, name: &str, password: &str) -> Result<()> {
    let admin = RoleId::new("administrator")?;
    let mut defined = PermissionRegistry::default();
    for permission in permissions(&[], &[]) {
        defined.register(permission)?;
    }
    let first_time = Roles::update(db, |roles| {
        if roles.get(&admin).is_some() {
            return Ok(false);
        }
        roles.add(Role::administrator(admin.clone(), "Administrator")?)?;
        for role in [RoleId::anonymous(), RoleId::authenticated()] {
            roles.grant(&role, &ACCESS_CONTENT, &defined)?;
        }
        Ok(true)
    })
    .await?;

    if first_time {
        let content = Content::new(db.clone())?;
        let tags = Vocabulary {
            id: "tags".into(),
            label: "Tags".into(),
        };
        content.create_vocabulary(&tags).await?;
        for (id, label) in [("article", "Article"), ("page", "Basic page")] {
            let body = FieldDefinition {
                name: "body".into(),
                label: "Body".into(),
                field_type: "rich_text".into(),
                required: false,
                multiple: false,
                vocabulary: None,
                options: vec![],
                content_types: vec![],
                image_style: None,
            };
            let tags = FieldDefinition {
                name: "tags".into(),
                label: "Tags".into(),
                field_type: "term".into(),
                required: false,
                multiple: true,
                vocabulary: Some(tags.id.clone()),
                options: vec![],
                content_types: vec![],
                image_style: None,
            };
            let fields = if id == "article" {
                vec![body, tags]
            } else {
                vec![body]
            };
            content
                .create_type(&ContentType {
                    preview_url: None,
                    workflow: None,
                    id: id.into(),
                    label: label.into(),
                    fields,
                    ..Default::default()
                })
                .await?;
        }
    }
    User::create(db, name, password, &[admin]).await?;
    Ok(())
}
