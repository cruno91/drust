use rustpal_auth::{Account, AccountPermissions, Permission, PermissionId};
use rustpal_core::Access;
use rustpal_entity::can_write_content;

use crate::Media;

pub const CREATE_MEDIA: PermissionId = PermissionId::new("create media");
pub const ADMINISTER_IMAGE_STYLES: PermissionId = PermissionId::new("administer image styles");
const EDIT_OWN: PermissionId = PermissionId::new("edit own media");
const EDIT_ANY: PermissionId = PermissionId::new("edit any media");
const DELETE_OWN: PermissionId = PermissionId::new("delete own media");
const DELETE_ANY: PermissionId = PermissionId::new("delete any media");

const ALL: [(PermissionId, &str); 6] = [
    (CREATE_MEDIA, "Media: upload"),
    (EDIT_OWN, "Media: edit own"),
    (EDIT_ANY, "Media: edit any"),
    (DELETE_OWN, "Media: delete own"),
    (DELETE_ANY, "Media: delete any"),
    (ADMINISTER_IMAGE_STYLES, "Media: administer image styles"),
];

pub fn permissions() -> Vec<Permission> {
    ALL.map(|(id, title)| Permission {
        restricted: id == ADMINISTER_IMAGE_STYLES,
        id,
        title: title.into(),
        provider: "media".into(),
    })
    .into()
}

/// Whether the account may see what is in the library. The links in it lead to
/// files that may not be published yet, so it is not for everyone.
pub fn can_browse(permissions: &AccountPermissions) -> bool {
    can_write_content(permissions)
        || ALL
            .iter()
            .any(|(id, _)| *id != ADMINISTER_IMAGE_STYLES && permissions.has(id))
}

impl Media {
    pub fn edit_access(&self, account: &Account, permissions: &AccountPermissions) -> Access {
        self.own_or_any(account, permissions, &EDIT_OWN, &EDIT_ANY)
    }

    pub fn delete_access(&self, account: &Account, permissions: &AccountPermissions) -> Access {
        self.own_or_any(account, permissions, &DELETE_OWN, &DELETE_ANY)
    }

    fn own_or_any(
        &self,
        account: &Account,
        permissions: &AccountPermissions,
        own: &PermissionId,
        any: &PermissionId,
    ) -> Access {
        let is_owner = self.owner.is_some() && self.owner == account.id();
        if is_owner {
            permissions.check(any).or(permissions.check(own))
        } else {
            permissions.check(any)
        }
    }
}
