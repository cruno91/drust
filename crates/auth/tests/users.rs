#![allow(clippy::unwrap_used)]

use rustpal_auth::{Error, Role, RoleId, Roles, User};
use sqlx::PgPool;

const PASSWORD: &str = "correct horse";

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn sessions_start_at_login_and_end_at_logout(db: PgPool) {
    let editor = RoleId::new("editor").unwrap();
    Roles::update(&db, |roles| roles.add(Role::new(editor.clone(), "Editor")))
        .await
        .unwrap();
    let id = User::create(&db, "Ada", PASSWORD, std::slice::from_ref(&editor))
        .await
        .unwrap();

    let token = User::log_in(&db, "ada", PASSWORD).await.unwrap().unwrap();
    let user = User::from_session(&db, &token).await.unwrap().unwrap();
    assert_eq!(user.name, "Ada");
    assert_eq!(user.account.id(), Some(id));
    assert!(user.account.roles().contains(&editor));
    assert!(user.account.roles().contains(&RoleId::authenticated()));

    User::log_out(&db, &token).await.unwrap();
    assert_eq!(User::from_session(&db, &token).await.unwrap(), None);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn wrong_credentials_are_refused(db: PgPool) {
    User::create(&db, "ada", PASSWORD, &[]).await.unwrap();
    assert_eq!(
        User::log_in(&db, "ada", "wrong password").await.unwrap(),
        None
    );
    assert_eq!(User::log_in(&db, "grace", PASSWORD).await.unwrap(), None);
    assert_eq!(User::from_session(&db, "made up").await.unwrap(), None);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn blocked_users_and_expired_sessions_lose_access(db: PgPool) {
    User::create(&db, "ada", PASSWORD, &[]).await.unwrap();
    let token = User::log_in(&db, "ada", PASSWORD).await.unwrap().unwrap();

    sqlx::query("UPDATE users SET active = false")
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(User::from_session(&db, &token).await.unwrap(), None);
    assert_eq!(User::log_in(&db, "ada", PASSWORD).await.unwrap(), None);

    sqlx::query("UPDATE users SET active = true")
        .execute(&db)
        .await
        .unwrap();
    assert!(User::from_session(&db, &token).await.unwrap().is_some());
    sqlx::query("UPDATE sessions SET expires_at = now()")
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(User::from_session(&db, &token).await.unwrap(), None);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn invalid_accounts_are_rejected(db: PgPool) {
    User::create(&db, "ada", PASSWORD, &[]).await.unwrap();
    let create = |name, password| User::create(&db, name, password, &[]);
    assert!(matches!(
        create(" ADA ", PASSWORD).await,
        Err(Error::NameTaken(_))
    ));
    assert!(matches!(create(" ", PASSWORD).await, Err(Error::EmptyName)));
    assert!(matches!(
        create("grace", "short").await,
        Err(Error::ShortPassword(_))
    ));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn role_changes_apply_to_open_sessions(db: PgPool) {
    let editor = RoleId::new("editor").unwrap();
    Roles::update(&db, |roles| roles.add(Role::new(editor.clone(), "Editor")))
        .await
        .unwrap();
    let id = User::create(&db, "ada", PASSWORD, &[]).await.unwrap();
    let token = User::log_in(&db, "ada", PASSWORD).await.unwrap().unwrap();

    for roles in [vec![editor], vec![]] {
        User::set_roles(&db, id, &roles).await.unwrap();
        assert_eq!(User::list(&db).await.unwrap()[0].roles, roles);
        let user = User::from_session(&db, &token).await.unwrap().unwrap();
        assert_eq!(user.account.roles().len(), roles.len() + 1);
    }
}
