use rustpal_auth::{Account, AccountPermissions, Permission, PermissionId};
use rustpal_core::{Access, CacheMetadata, Entity};

use crate::{ContentType, Node, State, Transition, Vocabulary, Workflow, taxonomy};

pub const ACCESS_CONTENT: PermissionId = PermissionId::new("access content");
pub const ADMINISTER_CONTENT_TYPES: PermissionId = PermissionId::new("administer content types");
pub const ADMINISTER_REDIRECTS: PermissionId = PermissionId::new("administer redirects");
const BYPASS: PermissionId = PermissionId::new("bypass node access");
const VIEW_REVISIONS: PermissionId = PermissionId::new("view all revisions");
const REVERT_REVISIONS: PermissionId = PermissionId::new("revert all revisions");
const VIEW_ANY_UNPUBLISHED: PermissionId = PermissionId::new("view any unpublished content");
const VIEW_OWN_UNPUBLISHED: PermissionId = PermissionId::new("view own unpublished content");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    View,
    Update,
    Delete,
    /// See the list of earlier versions. Each one also needs `View`.
    ViewHistory,
    /// Go back to an earlier version.
    Restore,
}

impl Node {
    pub fn access(
        &self,
        operation: Operation,
        account: &Account,
        permissions: &AccountPermissions,
    ) -> Access {
        let bypass = permissions.check(&BYPASS);
        if bypass.is_allowed() {
            return bypass;
        }
        let can_access = permissions.check(&ACCESS_CONTENT);
        if !can_access.is_allowed() {
            return can_access;
        }
        // The answer can change when the node does.
        let node = CacheMetadata {
            tags: self.cache_tag().into_iter().collect(),
            ..Default::default()
        };
        let access = match operation {
            Operation::View if self.is_published() => Access::allowed(),
            // Anyone who can edit a draft can see it.
            Operation::View => self
                .if_owner(account, permissions.check(&VIEW_OWN_UNPUBLISHED))
                .or(permissions.check(&VIEW_ANY_UNPUBLISHED))
                .or(self.change_access("edit", account, permissions)),
            Operation::Update => self.change_access("edit", account, permissions),
            Operation::Delete => self.change_access("delete", account, permissions),
            Operation::ViewHistory => self
                .access(Operation::View, account, permissions)
                .and(permissions.check(&VIEW_REVISIONS)),
            Operation::Restore => self
                .access(Operation::Update, account, permissions)
                .and(permissions.check(&REVERT_REVISIONS)),
        };
        can_access.and(access).with_cache(node)
    }

    fn change_access(
        &self,
        verb: &str,
        account: &Account,
        permissions: &AccountPermissions,
    ) -> Access {
        let check = |whose| permissions.check(&type_permission(verb, whose, &self.content_type));
        check(" any").or(self.if_owner(account, check(" own")))
    }

    fn if_owner(&self, account: &Account, access: Access) -> Access {
        let per_user = CacheMetadata::default().with_context("user");
        if self.owner.is_some() && self.owner == account.id() {
            access.with_cache(per_user)
        } else {
            Access::neutral("requires being the owner").with_cache(per_user)
        }
    }
}

impl Workflow {
    /// The transitions from any of the states that the account may use.
    /// Whoever bypasses node access may use all of them. Apart from this, the
    /// account needs access to the content itself.
    pub fn usable<'a>(
        &'a self,
        from: &'a [State],
        permissions: &'a AccountPermissions,
    ) -> impl Iterator<Item = &'a Transition> {
        let bypass = permissions.check(&BYPASS).is_allowed();
        self.leaving(from).filter(move |transition| {
            bypass || permissions.check(&self.permission(transition)).is_allowed()
        })
    }
}

impl ContentType {
    /// Whether the account may create content of this type.
    pub fn create_access(&self, permissions: &AccountPermissions) -> Access {
        let create = permissions.check(&type_permission("create", "", &self.id));
        permissions
            .check(&BYPASS)
            .or(permissions.check(&ACCESS_CONTENT).and(create))
    }
}

/// Whether the account may write content of any type.
pub fn can_write_content(permissions: &AccountPermissions) -> bool {
    permissions.has_any(|permission| {
        let id = permission.as_str();
        *permission == BYPASS
            || (id.ends_with(" content") && (id.starts_with("create ") || id.starts_with("edit ")))
    })
}

fn type_permission(verb: &str, whose: &str, content_type: &str) -> PermissionId {
    format!("{verb}{whose} {content_type} content").into()
}

/// Every permission for content and taxonomy, including those for each content
/// type and vocabulary.
pub fn permissions(types: &[ContentType], vocabularies: &[Vocabulary]) -> Vec<Permission> {
    let define = |id: PermissionId, title: String, restricted| Permission {
        id,
        title,
        provider: "node".into(),
        restricted,
    };
    let mut permissions = vec![
        define(ACCESS_CONTENT, "View published content".into(), false),
        define(
            VIEW_OWN_UNPUBLISHED,
            "View own unpublished content".into(),
            false,
        ),
        define(
            VIEW_ANY_UNPUBLISHED,
            "View any unpublished content".into(),
            false,
        ),
        define(VIEW_REVISIONS, "View content history".into(), false),
        define(
            REVERT_REVISIONS,
            "Restore earlier versions of content".into(),
            false,
        ),
        define(
            ADMINISTER_CONTENT_TYPES,
            "Manage content types".into(),
            true,
        ),
        define(BYPASS, "View, edit and delete all content".into(), true),
        define(ADMINISTER_REDIRECTS, "Manage redirects".into(), true),
    ];
    for content_type in types {
        for (verb, whose) in [
            ("create", ""),
            ("edit", " own"),
            ("edit", " any"),
            ("delete", " own"),
            ("delete", " any"),
        ] {
            let title = format!("{}: {verb}{whose} content", content_type.label);
            permissions.push(define(
                type_permission(verb, whose, &content_type.id),
                title,
                false,
            ));
        }
    }
    permissions.extend(taxonomy::permissions(vocabularies));
    permissions
}
