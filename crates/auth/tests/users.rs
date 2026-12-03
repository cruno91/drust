#![allow(clippy::unwrap_used)]

use std::net::{IpAddr, Ipv4Addr};

use rustpal_auth::{Error, Role, RoleId, Roles, User};
use sqlx::PgPool;

const HOME: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));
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

    let token = User::log_in(&db, "ada", PASSWORD, HOME)
        .await
        .unwrap()
        .unwrap();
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
        User::log_in(&db, "ada", "wrong password", HOME)
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        User::log_in(&db, "grace", PASSWORD, HOME).await.unwrap(),
        None
    );
    assert_eq!(User::from_session(&db, "made up").await.unwrap(), None);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn blocked_users_and_expired_sessions_lose_access(db: PgPool) {
    User::create(&db, "ada", PASSWORD, &[]).await.unwrap();
    let token = User::log_in(&db, "ada", PASSWORD, HOME)
        .await
        .unwrap()
        .unwrap();

    sqlx::query("UPDATE users SET active = false")
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(User::from_session(&db, &token).await.unwrap(), None);
    assert_eq!(
        User::log_in(&db, "ada", PASSWORD, HOME).await.unwrap(),
        None
    );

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
    let token = User::log_in(&db, "ada", PASSWORD, HOME)
        .await
        .unwrap()
        .unwrap();

    for roles in [vec![editor], vec![]] {
        User::set_roles(&db, id, &roles).await.unwrap();
        assert_eq!(User::list(&db).await.unwrap()[0].roles, roles);
        let user = User::from_session(&db, &token).await.unwrap().unwrap();
        assert_eq!(user.account.roles().len(), roles.len() + 1);
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn guessing_passwords_is_stopped(db: PgPool) {
    User::create(&db, "ada", PASSWORD, &[]).await.unwrap();
    User::create(&db, "grace", PASSWORD, &[]).await.unwrap();

    // A correct password starts the count again.
    for _ in 0..2 {
        for _ in 0..4 {
            assert_eq!(User::log_in(&db, "ada", "wrong", HOME).await.unwrap(), None);
        }
        assert!(
            User::log_in(&db, "ada", PASSWORD, HOME)
                .await
                .unwrap()
                .is_some()
        );
    }

    for _ in 0..5 {
        assert_eq!(User::log_in(&db, "ada", "wrong", HOME).await.unwrap(), None);
    }
    for name in ["ada", " ADA "] {
        let result = User::log_in(&db, name, PASSWORD, HOME).await;
        assert!(matches!(result, Err(Error::TooManyAttempts)));
    }
    // Other people, and the same person elsewhere, are not affected.
    let elsewhere = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 2));
    assert!(
        User::log_in(&db, "grace", PASSWORD, HOME)
            .await
            .unwrap()
            .is_some()
    );
    assert!(
        User::log_in(&db, "ada", PASSWORD, elsewhere)
            .await
            .unwrap()
            .is_some()
    );

    sqlx::query("UPDATE login_attempts SET attempted_at = now() - interval '16 minutes'")
        .execute(&db)
        .await
        .unwrap();
    assert!(
        User::log_in(&db, "ada", PASSWORD, HOME)
            .await
            .unwrap()
            .is_some()
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn guesses_sent_at_once_are_all_counted(db: PgPool) {
    User::create(&db, "ada", PASSWORD, &[]).await.unwrap();
    let guesses: Vec<_> = (0..20)
        .map(|_| {
            let db = db.clone();
            tokio::spawn(async move { User::log_in(&db, "ada", "wrong", HOME).await })
        })
        .collect();
    let mut checked = 0;
    for guess in guesses {
        checked += usize::from(guess.await.unwrap().is_ok());
    }
    assert!(checked <= 5, "{checked} guesses were checked");
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn trying_many_names_is_stopped(db: PgPool) {
    sqlx::query(
        "INSERT INTO login_attempts (name, network)
        SELECT 'user' || n, '192.0.2.1' FROM generate_series(1, 50) AS n",
    )
    .execute(&db)
    .await
    .unwrap();
    let result = User::log_in(&db, "new", PASSWORD, HOME).await;
    assert!(matches!(result, Err(Error::TooManyAttempts)));
}
