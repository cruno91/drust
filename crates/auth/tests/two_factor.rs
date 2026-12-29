#![allow(clippy::unwrap_used)]

use std::net::{IpAddr, Ipv4Addr};

use rustpal_auth::{Error, LogIn, User, UserId, totp};
use rustpal_core::SecretKey;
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
    match User::log_in_as(db, name, PASSWORD, HOME).await.unwrap() {
        LogIn::Challenge(token) => token,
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
        User::log_in_as(&db, "grace", PASSWORD, HOME).await.unwrap(),
        LogIn::Session(_)
    ));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_wrong_password_gets_no_challenge(db: PgPool) {
    enrolled(&db, "ada").await;
    assert_eq!(
        User::log_in_as(&db, "ada", "wrong password", HOME)
            .await
            .unwrap(),
        LogIn::Refused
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
        User::log_in_as(&db, "ada", PASSWORD, HOME).await.unwrap(),
        LogIn::Session(_)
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
        User::log_in_as(&db, "ada", PASSWORD, HOME).await.unwrap(),
        LogIn::Session(_)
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

fn key() -> SecretKey {
    SecretKey::parse("AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=").unwrap()
}

fn now_code(secret: &[u8], offset: i64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    totp::code(
        secret,
        totp::step_at(now).checked_add_signed(offset).unwrap(),
    )
}

/// Sets up an app for a new person and returns the secret and recovery codes.
async fn set_up(db: &PgPool, name: &str) -> (UserId, Vec<u8>, Vec<String>) {
    let id = User::create(db, name, PASSWORD, &[]).await.unwrap();
    let secret = User::start_two_factor(db, &key(), id, PASSWORD, HOME)
        .await
        .unwrap();
    let codes = User::confirm_two_factor(db, &key(), id, &now_code(&secret, 0), HOME)
        .await
        .unwrap()
        .unwrap();
    (id, secret, codes)
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn setting_up_needs_a_right_code_and_then_logging_in_needs_one(db: PgPool) {
    let id = User::create(&db, "ada", PASSWORD, &[]).await.unwrap();
    let secret = User::start_two_factor(&db, &key(), id, PASSWORD, HOME)
        .await
        .unwrap();
    assert!(!User::has_two_factor(&db, id).await.unwrap());
    assert!(
        User::confirm_two_factor(&db, &key(), id, "abcdef", HOME)
            .await
            .unwrap()
            .is_none()
    );
    assert!(!User::has_two_factor(&db, id).await.unwrap());
    let codes = User::confirm_two_factor(&db, &key(), id, &now_code(&secret, 0), HOME)
        .await
        .unwrap();
    assert_eq!(codes.map(|codes| codes.len()), Some(10));
    assert!(User::has_two_factor(&db, id).await.unwrap());
    assert!(matches!(
        User::log_in_as(&db, "ada", PASSWORD, HOME).await.unwrap(),
        LogIn::Challenge(_)
    ));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn the_secret_is_encrypted_at_rest(db: PgPool) {
    let id = User::create(&db, "ada", PASSWORD, &[]).await.unwrap();
    let secret = User::start_two_factor(&db, &key(), id, PASSWORD, HOME)
        .await
        .unwrap();
    let stored = sqlx::query_scalar!("SELECT secret FROM user_totp WHERE user_id = $1", id.0)
        .fetch_one(&db)
        .await
        .unwrap();
    let base32 = totp::encode_secret(&secret);
    assert!(!String::from_utf8_lossy(&stored).contains(&base32));
    assert!(!stored.windows(secret.len()).any(|window| window == secret));
    assert_eq!(
        User::pending_two_factor(&db, &key(), id).await.unwrap(),
        Some(secret)
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_code_cannot_be_used_twice(db: PgPool) {
    let (id, secret, _) = set_up(&db, "ada").await;
    // The code used to set up counts as used. The next step's code is new.
    let code = now_code(&secret, 1);
    assert!(
        User::check_second_step(&db, Some(&key()), id, &code, HOME)
            .await
            .unwrap()
    );
    assert!(
        !User::check_second_step(&db, Some(&key()), id, &code, HOME)
            .await
            .unwrap()
    );
    assert!(
        !User::check_second_step(&db, Some(&key()), id, &now_code(&secret, 0), HOME)
            .await
            .unwrap()
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn the_code_used_to_set_up_cannot_be_used_to_log_in(db: PgPool) {
    let id = User::create(&db, "ada", PASSWORD, &[]).await.unwrap();
    let secret = User::start_two_factor(&db, &key(), id, PASSWORD, HOME)
        .await
        .unwrap();
    // The very code that was used, not one made again: that could fall in the
    // next 30-second step, and be a new code.
    let code = now_code(&secret, 0);
    User::confirm_two_factor(&db, &key(), id, &code, HOME)
        .await
        .unwrap()
        .unwrap();
    assert!(
        !User::check_second_step(&db, Some(&key()), id, &code, HOME)
            .await
            .unwrap()
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_recovery_code_stands_in_for_a_code_once(db: PgPool) {
    let (id, _, codes) = set_up(&db, "ada").await;
    assert!(
        User::check_second_step(&db, Some(&key()), id, &codes[3], HOME)
            .await
            .unwrap()
    );
    assert!(
        !User::check_second_step(&db, Some(&key()), id, &codes[3], HOME)
            .await
            .unwrap()
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn entering_codes_is_limited(db: PgPool) {
    let (id, _, _) = set_up(&db, "ada").await;
    let mut refused = false;
    for _ in 0..10 {
        match User::check_second_step(&db, Some(&key()), id, "111111", HOME).await {
            Err(Error::TooManyAttempts) => refused = true,
            Ok(false) => {}
            other => panic!("unexpected {other:?}"),
        }
    }
    assert!(refused);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn turning_off_needs_the_password_and_a_code(db: PgPool) {
    let (id, _, codes) = set_up(&db, "ada").await;
    let wrong_password =
        User::disable_two_factor(&db, &key(), id, "nope nope", &codes[0], HOME).await;
    assert!(matches!(wrong_password, Err(Error::WrongPassword)));
    let wrong_code = User::disable_two_factor(&db, &key(), id, PASSWORD, "999999", HOME).await;
    assert!(matches!(wrong_code, Err(Error::WrongCode)));
    assert!(User::has_two_factor(&db, id).await.unwrap());
    User::disable_two_factor(&db, &key(), id, PASSWORD, &codes[0], HOME)
        .await
        .unwrap();
    assert!(!User::has_two_factor(&db, id).await.unwrap());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn setting_up_again_is_refused_once_confirmed(db: PgPool) {
    let (id, _, _) = set_up(&db, "ada").await;
    assert!(matches!(
        User::start_two_factor(&db, &key(), id, PASSWORD, HOME).await,
        Err(Error::TwoFactorSet)
    ));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn new_recovery_codes_need_a_code_first(db: PgPool) {
    let (id, _, codes) = set_up(&db, "ada").await;
    assert!(matches!(
        User::renew_recovery_codes(&db, &key(), id, PASSWORD, "999999", HOME).await,
        Err(Error::WrongCode)
    ));
    let fresh = User::renew_recovery_codes(&db, &key(), id, PASSWORD, &codes[0], HOME)
        .await
        .unwrap();
    assert_eq!(fresh.len(), 10);
    assert!(
        !User::check_second_step(&db, Some(&key()), id, &codes[1], HOME)
            .await
            .unwrap()
    );
}

fn address(n: u8) -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(198, 51, 100, n))
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn correct_codes_from_one_address_do_not_block_password_logins(db: PgPool) {
    // Fifty-five people behind one address, each with a right code, and then
    // a password login from the same address.
    for index in 0..55 {
        let name = format!("person{index}");
        let id = User::create(&db, &name, PASSWORD, &[]).await.unwrap();
        let secret = User::start_two_factor(&db, &key(), id, PASSWORD, HOME)
            .await
            .unwrap();
        User::confirm_two_factor(&db, &key(), id, &now_code(&secret, -1), HOME)
            .await
            .unwrap()
            .unwrap();
        assert!(
            User::check_second_step(&db, Some(&key()), id, &now_code(&secret, 1), HOME)
                .await
                .unwrap()
        );
    }
    User::create(&db, "late", PASSWORD, &[]).await.unwrap();
    assert!(
        User::log_in(&db, "late", PASSWORD, HOME)
            .await
            .unwrap()
            .is_some()
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn one_person_can_log_in_with_several_codes_in_a_row(db: PgPool) {
    let (id, _, codes) = set_up(&db, "ada").await;
    for code in codes.iter().take(8) {
        assert!(
            User::check_second_step(&db, Some(&key()), id, code, HOME)
                .await
                .unwrap()
        );
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn wrong_codes_from_many_addresses_lock_the_account(db: PgPool) {
    let (id, secret, codes) = set_up(&db, "ada").await;
    for n in 1..=10 {
        let result = User::check_second_step(&db, Some(&key()), id, "123456", address(n)).await;
        assert!(!result.unwrap());
    }
    // The eleventh from yet another address is refused, and so is a right one.
    for entered in ["123456".to_owned(), now_code(&secret, 1), codes[0].clone()] {
        let result = User::check_second_step(&db, Some(&key()), id, &entered, address(99)).await;
        assert!(matches!(result, Err(Error::TooManyAttempts)));
    }
    // Starting over with the password does not help either.
    assert!(matches!(
        User::log_in_as(&db, "ada", PASSWORD, address(100)).await,
        Err(Error::TooManyAttempts)
    ));
    assert!(User::second_step_locked(&db, id).await.unwrap());
    // Other accounts are not affected.
    let (other, _, other_codes) = set_up(&db, "grace").await;
    assert!(
        User::check_second_step(&db, Some(&key()), other, &other_codes[0], address(99))
            .await
            .unwrap()
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn wrong_recovery_codes_count_against_the_account_too(db: PgPool) {
    let (id, _, _) = set_up(&db, "ada").await;
    for n in 1..=10 {
        let wrong = format!("aaaa-aaaa-aaaa-{n:04}");
        let result = User::check_second_step(&db, Some(&key()), id, &wrong, address(n)).await;
        assert!(!result.unwrap());
    }
    assert!(User::second_step_locked(&db, id).await.unwrap());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn without_a_key_recovery_codes_work_and_app_codes_do_not(db: PgPool) {
    let (id, secret, codes) = set_up(&db, "ada").await;
    assert!(
        !User::check_second_step(&db, None, id, &now_code(&secret, 1), HOME)
            .await
            .unwrap()
    );
    assert!(
        User::check_second_step(&db, None, id, &codes[0], HOME)
            .await
            .unwrap()
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn setting_up_asks_for_the_password(db: PgPool) {
    let id = User::create(&db, "ada", PASSWORD, &[]).await.unwrap();
    let result = User::start_two_factor(&db, &key(), id, "wrong password", HOME).await;
    assert!(matches!(result, Err(Error::WrongPassword)));
    let stored = sqlx::query_scalar!(r#"SELECT count(*) AS "n!" FROM user_totp"#)
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(stored, 0);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn recovery_codes_have_sixteen_characters(db: PgPool) {
    let (_, _, codes) = set_up(&db, "ada").await;
    assert!(codes.iter().all(|code| code.replace('-', "").len() == 16));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn new_recovery_codes_need_the_password_too(db: PgPool) {
    let (id, secret, codes) = set_up(&db, "ada").await;
    let result = User::renew_recovery_codes(
        &db,
        &key(),
        id,
        "not the password",
        &now_code(&secret, 1),
        HOME,
    )
    .await;
    assert!(matches!(result, Err(Error::WrongPassword)));
    // The old codes still work, and nothing was renewed.
    assert!(
        User::check_second_step(&db, Some(&key()), id, &codes[0], HOME)
            .await
            .unwrap()
    );
}
