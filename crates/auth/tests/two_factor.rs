#![allow(clippy::unwrap_used)]

use std::net::{IpAddr, Ipv4Addr};

use rustpal_auth::{LogIn, User, UserId};
use sqlx::PgPool;

const HOME: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));
const PASSWORD: &str = "correct horse";

/// A person whose authenticator app is confirmed. The secret is not a real
/// one: these tests do not check codes.
async fn enrolled(db: &PgPool, name: &str) -> UserId {
    let id = User::create(db, name, PASSWORD, &[]).await.unwrap();
    sqlx::query!(
        "INSERT INTO user_totp (user_id, secret, confirmed_at) VALUES ($1, '\\x00', now())",
        id.0
    )
    .execute(db)
    .await
    .unwrap();
    id
}

async fn challenge(db: &PgPool, name: &str) -> String {
    match User::log_in_step(db, name, PASSWORD, HOME).await.unwrap() {
        Some(LogIn::Challenge(token)) => token,
        other => panic!("expected a challenge, got {other:?}"),
    }
}

async fn sessions(db: &PgPool) -> i64 {
    sqlx::query_scalar!(r#"SELECT count(*) AS "count!" FROM sessions"#)
        .fetch_one(db)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_correct_password_starts_no_session_when_a_code_is_needed(db: PgPool) {
    enrolled(&db, "ada").await;
    let token = challenge(&db, "ada").await;
    assert_eq!(sessions(&db).await, 0);
    assert_eq!(
        User::log_in(&db, "ada", PASSWORD, HOME).await.unwrap(),
        None
    );
    assert!(User::challenge_user(&db, &token).await.unwrap().is_some());
    assert!(User::finish_challenge(&db, &token).await.unwrap().is_some());
    assert_eq!(sessions(&db).await, 1);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn people_without_two_factor_log_in_as_before(db: PgPool) {
    User::create(&db, "grace", PASSWORD, &[]).await.unwrap();
    assert!(matches!(
        User::log_in_step(&db, "grace", PASSWORD, HOME)
            .await
            .unwrap(),
        Some(LogIn::Session(_))
    ));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_wrong_password_gets_no_challenge(db: PgPool) {
    enrolled(&db, "ada").await;
    assert_eq!(
        User::log_in_step(&db, "ada", "wrong password", HOME)
            .await
            .unwrap(),
        None
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_challenge_can_finish_only_once(db: PgPool) {
    enrolled(&db, "ada").await;
    let token = challenge(&db, "ada").await;
    assert!(User::finish_challenge(&db, &token).await.unwrap().is_some());
    assert!(User::finish_challenge(&db, &token).await.unwrap().is_none());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn an_expired_challenge_is_refused(db: PgPool) {
    enrolled(&db, "ada").await;
    let token = challenge(&db, "ada").await;
    sqlx::query!("UPDATE login_challenge SET expires_at = now() - interval '1 second'")
        .execute(&db)
        .await
        .unwrap();
    assert!(User::challenge_user(&db, &token).await.unwrap().is_none());
    assert!(User::finish_challenge(&db, &token).await.unwrap().is_none());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn five_wrong_codes_end_the_challenge(db: PgPool) {
    enrolled(&db, "ada").await;
    let token = challenge(&db, "ada").await;
    for _ in 0..4 {
        User::fail_challenge(&db, &token).await.unwrap();
    }
    assert!(User::challenge_user(&db, &token).await.unwrap().is_some());
    User::fail_challenge(&db, &token).await.unwrap();
    assert!(User::challenge_user(&db, &token).await.unwrap().is_none());
    assert!(User::finish_challenge(&db, &token).await.unwrap().is_none());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_recovery_code_works_once_and_is_stored_only_as_a_hash(db: PgPool) {
    let id = enrolled(&db, "ada").await;
    let codes = User::new_recovery_codes(&db, id).await.unwrap();
    assert_eq!(codes.len(), 10);
    assert_eq!(User::recovery_codes_left(&db, id).await.unwrap(), 10);

    let stored = sqlx::query_scalar!(
        "SELECT code_hash FROM recovery_code WHERE user_id = $1",
        id.0
    )
    .fetch_all(&db)
    .await
    .unwrap();
    for code in &codes {
        let plain = code.replace('-', "");
        assert!(
            stored
                .iter()
                .all(|hash| hash != plain.as_bytes() && hash.len() == 32)
        );
    }

    assert!(User::use_recovery_code(&db, id, &codes[0]).await.unwrap());
    assert!(!User::use_recovery_code(&db, id, &codes[0]).await.unwrap());
    assert!(
        !User::use_recovery_code(&db, id, "aaaaa-aaaaa")
            .await
            .unwrap()
    );
    assert_eq!(User::recovery_codes_left(&db, id).await.unwrap(), 9);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_recovery_code_of_someone_else_does_not_work(db: PgPool) {
    let ada = enrolled(&db, "ada").await;
    let grace = enrolled(&db, "grace").await;
    let codes = User::new_recovery_codes(&db, ada).await.unwrap();
    assert!(
        !User::use_recovery_code(&db, grace, &codes[0])
            .await
            .unwrap()
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn new_recovery_codes_replace_the_old_ones(db: PgPool) {
    let id = enrolled(&db, "ada").await;
    let old = User::new_recovery_codes(&db, id).await.unwrap();
    User::new_recovery_codes(&db, id).await.unwrap();
    assert!(!User::use_recovery_code(&db, id, &old[0]).await.unwrap());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn removing_two_factor_removes_everything_and_logging_in_is_plain_again(db: PgPool) {
    let id = enrolled(&db, "ada").await;
    User::new_recovery_codes(&db, id).await.unwrap();
    let token = challenge(&db, "ada").await;
    User::remove_two_factor(&db, id).await.unwrap();
    assert!(!User::has_two_factor(&db, id).await.unwrap());
    assert_eq!(User::recovery_codes_left(&db, id).await.unwrap(), 0);
    assert!(User::challenge_user(&db, &token).await.unwrap().is_none());
    assert!(matches!(
        User::log_in_step(&db, "ada", PASSWORD, HOME).await.unwrap(),
        Some(LogIn::Session(_))
    ));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn an_unconfirmed_app_does_not_ask_for_a_code(db: PgPool) {
    let id = User::create(&db, "ada", PASSWORD, &[]).await.unwrap();
    sqlx::query!(
        "INSERT INTO user_totp (user_id, secret) VALUES ($1, '\\x00')",
        id.0
    )
    .execute(&db)
    .await
    .unwrap();
    assert!(matches!(
        User::log_in_step(&db, "ada", PASSWORD, HOME).await.unwrap(),
        Some(LogIn::Session(_))
    ));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn deleting_a_user_removes_their_two_factor_rows(db: PgPool) {
    let id = enrolled(&db, "ada").await;
    User::new_recovery_codes(&db, id).await.unwrap();
    challenge(&db, "ada").await;
    sqlx::query!("DELETE FROM users WHERE id = $1", id.0)
        .execute(&db)
        .await
        .unwrap();
    let counts = sqlx::query!(
        r#"SELECT (SELECT count(*) FROM user_totp) AS "totp!",
            (SELECT count(*) FROM recovery_code) AS "codes!",
            (SELECT count(*) FROM login_challenge) AS "challenges!""#
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!((counts.totp, counts.codes, counts.challenges), (0, 0, 0));
}
