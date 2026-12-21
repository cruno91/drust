use rustpal_auth::{Permission, PermissionId};

pub const VIEW_SITE_REPORTS: PermissionId = PermissionId::new("view site reports");

pub fn permissions() -> Vec<Permission> {
    vec![Permission {
        id: VIEW_SITE_REPORTS,
        title: "View the log and the status of the site".into(),
        provider: "system".into(),
        restricted: true,
    }]
}
