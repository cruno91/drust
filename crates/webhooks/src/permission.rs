use rustpal_auth::{Permission, PermissionId};

pub const ADMINISTER_WEBHOOKS: PermissionId = PermissionId::new("administer webhooks");

pub fn permissions() -> Vec<Permission> {
    vec![Permission {
        id: ADMINISTER_WEBHOOKS,
        title: "Add and change webhooks, which send news about content to other websites".into(),
        provider: "webhooks".into(),
        restricted: true,
    }]
}
