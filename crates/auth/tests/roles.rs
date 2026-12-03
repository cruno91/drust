#![allow(clippy::unwrap_used)]

use rustpal_auth::{
    Account, Error, Permission, PermissionId, PermissionRegistry, Role, RoleId, Roles,
};
use rustpal_cache::{Cache, Snapshot};
use sqlx::PgPool;

const EDIT: PermissionId = PermissionId::new("edit any article content");

fn defined() -> PermissionRegistry {
    let mut registry = PermissionRegistry::default();
    registry
        .register(Permission {
            id: EDIT,
            title: "Edit any article".into(),
            provider: "node".into(),
            restricted: false,
        })
        .unwrap();
    registry
}

async fn load(db: &PgPool) -> Roles {
    Roles::load(&mut db.acquire().await.unwrap()).await.unwrap()
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn roles_survive_a_reload(db: PgPool) {
    let editor = RoleId::new("editor").unwrap();
    let admin = RoleId::new("administrator").unwrap();
    Roles::update(&db, |roles| {
        roles.add(Role::new(editor.clone(), "Editor"))?;
        roles.add(Role::administrator(admin.clone(), "Administrator")?)?;
        roles.grant(&editor, &EDIT, &defined())
    })
    .await
    .unwrap();

    let roles = load(&db).await;
    assert_eq!(roles.iter().count(), 4);
    assert!(roles.get(&editor).unwrap().grants().contains(&EDIT));
    assert!(
        roles
            .get(&admin)
            .unwrap()
            .grants()
            .contains(&PermissionId::new("anything"))
    );

    Roles::update(&db, |roles| roles.remove(&editor))
        .await
        .unwrap();
    assert!(load(&db).await.get(&editor).is_none());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_failed_update_saves_nothing(db: PgPool) {
    let editor = RoleId::new("editor").unwrap();
    let result = Roles::update(&db, |roles| {
        roles.add(Role::new(editor.clone(), "Editor"))?;
        roles.grant(&editor, &PermissionId::new("typo"), &defined())
    })
    .await;
    assert!(matches!(result, Err(Error::UnknownPermission(_))));
    assert!(load(&db).await.get(&editor).is_none());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn concurrent_updates_are_all_kept(db: PgPool) {
    let add = |id: &'static str| {
        let db = db.clone();
        async move {
            Roles::update(&db, |roles| roles.add(Role::new(RoleId::new(id)?, id)))
                .await
                .unwrap();
        }
    };
    tokio::join!(add("a"), add("b"), add("c"));
    assert_eq!(load(&db).await.iter().count(), 5);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn changing_roles_invalidates_cached_access(db: PgPool) {
    let access = load(&db)
        .await
        .permissions_for(&Account::anonymous())
        .check(&EDIT);
    let cache = Cache::new(db.clone(), 10);
    let snapshot = Snapshot::take(&db).await.unwrap();
    cache.set("page".into(), "denied", &access.cache, snapshot);
    assert_eq!(cache.get("page").await.unwrap(), Some("denied"));

    Roles::update(&db, |roles| {
        roles.grant(&RoleId::anonymous(), &EDIT, &defined())
    })
    .await
    .unwrap();
    assert_eq!(cache.get("page").await.unwrap(), None);
}
