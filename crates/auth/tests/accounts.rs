#![allow(clippy::unwrap_used)]

use std::net::{IpAddr, Ipv4Addr};

use rustpal_auth::{AccountLink, Error, NewUser, Purpose, User, Verified};
use serde_json::json;
use sqlx::PgPool;

const HOME: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));
const PASSWORD: &str = "correct horse";

async fn user_with_email(db: &PgPool, name: &str, email: &str) -> rustpal_auth::UserId {
    User::create_with(
        db,
        NewUser {
            name,
            email: Some(email),
            password: PASSWORD,
            roles: &[],
            active: true,
            unverified: false,
        },
    )
    .await
    .unwrap()
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn people_log_in_with_their_email_address(db: PgPool) {
    user_with_email(&db, "ada", " Ada@Example.com ").await;
    let token = User::log_in(&db, "ADA@example.COM", PASSWORD, HOME)
        .await
        .unwrap();
    assert!(token.is_some());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn an_email_address_can_be_used_once_whatever_its_case(db: PgPool) {
    user_with_email(&db, "ada", "ada@example.com").await;
    let again = User::create_with(
        &db,
        NewUser {
            name: "bob",
            email: Some("ADA@example.com"),
            password: PASSWORD,
            roles: &[],
            active: true,
            unverified: false,
        },
    )
    .await;
    assert!(matches!(again, Err(Error::EmailTaken(_))));
    let bob = User::create(&db, "bob", PASSWORD, &[]).await.unwrap();
    assert!(matches!(
        User::set_email(&db, bob, Some("ada@example.com")).await,
        Err(Error::EmailTaken(_))
    ));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn email_addresses_must_look_right(db: PgPool) {
    let bob = User::create(&db, "bob", PASSWORD, &[]).await.unwrap();
    for email in ["nope", "@example.com", "a@", "a b@example.com", "a@b@c"] {
        assert!(
            matches!(
                User::set_email(&db, bob, Some(email)).await,
                Err(Error::InvalidEmail)
            ),
            "{email}"
        );
    }
    let long = format!("{}@example.com", "a".repeat(250));
    assert!(User::set_email(&db, bob, Some(&long)).await.is_err());
    User::set_email(&db, bob, Some("bob@example.com"))
        .await
        .unwrap();
    User::set_email(&db, bob, Some("  ")).await.unwrap();
    assert_eq!(User::profile(&db, bob).await.unwrap().0, None);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn names_cannot_look_like_email_addresses(db: PgPool) {
    let result = User::create(&db, "ada@example.com", PASSWORD, &[]).await;
    assert!(matches!(result, Err(Error::InvalidName)));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn profile_fields_are_kept(db: PgPool) {
    let id = User::create(&db, "ada", PASSWORD, &[]).await.unwrap();
    User::set_fields(&db, id, &json!({ "bio": "Hello" }))
        .await
        .unwrap();
    assert_eq!(
        User::profile(&db, id).await.unwrap().1,
        json!({ "bio": "Hello" })
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn changing_the_password_ends_the_other_sessions(db: PgPool) {
    let id = User::create(&db, "ada", PASSWORD, &[]).await.unwrap();
    let here = User::log_in(&db, "ada", PASSWORD, HOME)
        .await
        .unwrap()
        .unwrap();
    let elsewhere = User::log_in(&db, "ada", PASSWORD, HOME)
        .await
        .unwrap()
        .unwrap();

    let wrong = User::change_password(&db, id, "wrong password", "a new password", &here).await;
    assert!(matches!(wrong, Err(Error::WrongPassword)));
    assert!(User::from_session(&db, &elsewhere).await.unwrap().is_some());

    User::change_password(&db, id, PASSWORD, "a new password", &here)
        .await
        .unwrap();
    assert!(User::from_session(&db, &here).await.unwrap().is_some());
    assert!(User::from_session(&db, &elsewhere).await.unwrap().is_none());
    assert!(
        User::log_in(&db, "ada", "a new password", HOME)
            .await
            .unwrap()
            .is_some()
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_link_works_once_and_only_for_its_purpose(db: PgPool) {
    let id = User::create(&db, "ada", PASSWORD, &[]).await.unwrap();
    let token = AccountLink::create(&db, id, Purpose::Reset).await.unwrap();
    assert_eq!(
        AccountLink::redeem(&db, &token, Purpose::Verify)
            .await
            .unwrap(),
        None
    );
    assert!(
        AccountLink::check(&db, &token, Purpose::Reset)
            .await
            .unwrap()
    );
    assert_eq!(
        AccountLink::redeem(&db, &token, Purpose::Reset)
            .await
            .unwrap(),
        Some(id)
    );
    assert_eq!(
        AccountLink::redeem(&db, &token, Purpose::Reset)
            .await
            .unwrap(),
        None
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn an_expired_link_does_not_work(db: PgPool) {
    let id = User::create(&db, "ada", PASSWORD, &[]).await.unwrap();
    let token = AccountLink::create(&db, id, Purpose::Reset).await.unwrap();
    sqlx::query!("UPDATE account_links SET expires_at = now() - interval '1 second'")
        .execute(&db)
        .await
        .unwrap();
    assert!(
        !AccountLink::check(&db, &token, Purpose::Reset)
            .await
            .unwrap()
    );
    assert_eq!(
        AccountLink::redeem(&db, &token, Purpose::Reset)
            .await
            .unwrap(),
        None
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn links_last_an_hour_to_reset_and_a_day_to_verify(db: PgPool) {
    let id = User::create(&db, "ada", PASSWORD, &[]).await.unwrap();
    AccountLink::create(&db, id, Purpose::Reset).await.unwrap();
    AccountLink::create(&db, id, Purpose::Verify).await.unwrap();
    let hours = sqlx::query_scalar!(
        r#"SELECT round(extract(epoch FROM expires_at - now()) / 3600)::int AS "hours!"
        FROM account_links ORDER BY purpose"#
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(hours, [1, 24]);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn resetting_the_password_ends_sessions_and_other_reset_links(db: PgPool) {
    let id = User::create(&db, "ada", PASSWORD, &[]).await.unwrap();
    let session = User::log_in(&db, "ada", PASSWORD, HOME)
        .await
        .unwrap()
        .unwrap();
    let other = AccountLink::create(&db, id, Purpose::Reset).await.unwrap();

    User::reset_password(&db, id, "a new password")
        .await
        .unwrap();
    assert!(User::from_session(&db, &session).await.unwrap().is_none());
    assert!(
        !AccountLink::check(&db, &other, Purpose::Reset)
            .await
            .unwrap()
    );
    assert!(
        User::log_in(&db, "ada", "a new password", HOME)
            .await
            .unwrap()
            .is_some()
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn reset_requests_only_start_for_active_accounts_and_are_limited(db: PgPool) {
    let id = user_with_email(&db, "ada", "ada@example.com").await;
    assert!(
        User::start_reset(&db, "nobody@example.com", HOME)
            .await
            .unwrap()
            .is_none()
    );
    let (to, _) = User::start_reset(&db, "ADA@example.com", HOME)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(to, "ada@example.com");

    User::set_active(&db, id, false).await.unwrap();
    assert!(
        User::start_reset(&db, "ada@example.com", HOME)
            .await
            .unwrap()
            .is_none()
    );

    // Five requests were made for this address, so the sixth is refused.
    for _ in 0..3 {
        User::start_reset(&db, "ada@example.com", HOME)
            .await
            .unwrap();
    }
    let result = User::start_reset(&db, "ada@example.com", HOME).await;
    assert!(matches!(result, Err(Error::TooManyAttempts)));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn verifying_activates_or_waits_for_approval(db: PgPool) {
    for (approval, name) in [(false, "ada"), (true, "bob")] {
        let id = User::create_with(
            &db,
            NewUser {
                name,
                email: Some(&format!("{name}@example.com")),
                password: PASSWORD,
                roles: &[],
                active: false,
                unverified: true,
            },
        )
        .await
        .unwrap();
        assert!(
            User::log_in(&db, name, PASSWORD, HOME)
                .await
                .unwrap()
                .is_none()
        );

        let token = AccountLink::create(&db, id, Purpose::Verify).await.unwrap();
        let result = User::verify(&db, &token, approval).await.unwrap();
        let expected = if approval {
            Verified::AwaitingApproval
        } else {
            Verified::Active
        };
        assert_eq!(result, expected);
        assert_eq!(
            User::log_in(&db, name, PASSWORD, HOME)
                .await
                .unwrap()
                .is_some(),
            !approval
        );
        assert_eq!(
            User::verify(&db, &token, approval).await.unwrap(),
            Verified::Invalid
        );
    }
    let waiting: Vec<_> = User::list(&db)
        .await
        .unwrap()
        .into_iter()
        .filter(|user| user.awaiting_approval)
        .map(|user| user.name)
        .collect();
    assert_eq!(waiting, ["bob"]);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_blocked_person_is_not_activated_by_an_old_link(db: PgPool) {
    let id = user_with_email(&db, "ada", "ada@example.com").await;
    let token = AccountLink::create(&db, id, Purpose::Verify).await.unwrap();
    User::set_active(&db, id, false).await.unwrap();
    assert_eq!(
        User::verify(&db, &token, false).await.unwrap(),
        Verified::Invalid
    );
    assert!(
        User::log_in(&db, "ada", PASSWORD, HOME)
            .await
            .unwrap()
            .is_none()
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn blocking_a_waiting_account_rejects_it(db: PgPool) {
    let id = User::create_with(
        &db,
        NewUser {
            name: "eve",
            email: Some("eve@example.com"),
            password: PASSWORD,
            roles: &[],
            active: false,
            unverified: true,
        },
    )
    .await
    .unwrap();
    let token = AccountLink::create(&db, id, Purpose::Verify).await.unwrap();
    assert_eq!(
        User::verify(&db, &token, true).await.unwrap(),
        Verified::AwaitingApproval
    );
    assert!(User::list(&db).await.unwrap()[0].awaiting_approval);
    User::set_active(&db, id, false).await.unwrap();
    assert!(
        User::list(&db)
            .await
            .unwrap()
            .iter()
            .all(|user| !user.awaiting_approval)
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn blocking_an_unconfirmed_account_cancels_its_link(db: PgPool) {
    let id = User::create_with(
        &db,
        NewUser {
            name: "eve",
            email: Some("eve@example.com"),
            password: PASSWORD,
            roles: &[],
            active: false,
            unverified: true,
        },
    )
    .await
    .unwrap();
    let token = AccountLink::create(&db, id, Purpose::Verify).await.unwrap();
    User::set_active(&db, id, false).await.unwrap();
    assert!(
        !AccountLink::check(&db, &token, Purpose::Verify)
            .await
            .unwrap()
    );
    assert_eq!(
        User::verify(&db, &token, false).await.unwrap(),
        Verified::Invalid
    );
    assert!(
        User::log_in(&db, "eve", PASSWORD, HOME)
            .await
            .unwrap()
            .is_none()
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn changing_the_password_or_address_cancels_links_sent_before(db: PgPool) {
    let id = user_with_email(&db, "ada", "ada@example.com").await;
    let reset = AccountLink::create(&db, id, Purpose::Reset).await.unwrap();
    let session = User::log_in(&db, "ada", PASSWORD, HOME)
        .await
        .unwrap()
        .unwrap();
    User::change_password(&db, id, PASSWORD, "a new password", &session)
        .await
        .unwrap();
    assert!(
        !AccountLink::check(&db, &reset, Purpose::Reset)
            .await
            .unwrap()
    );

    let reset = AccountLink::create(&db, id, Purpose::Reset).await.unwrap();
    let verify = AccountLink::create(&db, id, Purpose::Verify).await.unwrap();
    User::set_email(&db, id, Some("new@example.com"))
        .await
        .unwrap();
    assert!(
        !AccountLink::check(&db, &reset, Purpose::Reset)
            .await
            .unwrap()
    );
    assert!(
        !AccountLink::check(&db, &verify, Purpose::Verify)
            .await
            .unwrap()
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_name_wins_over_an_address_that_is_the_same(db: PgPool) {
    // Older sites can have names that look like addresses.
    let ada = user_with_email(&db, "ada", "ada@example.com").await;
    let other = User::create(&db, "other", "other password", &[])
        .await
        .unwrap();
    sqlx::query!(
        "UPDATE users SET name = 'ada@example.com', email = NULL WHERE id = $1",
        other.0
    )
    .execute(&db)
    .await
    .unwrap();
    sqlx::query!(
        "UPDATE users SET email = 'ada@example.com' WHERE id = $1",
        ada.0
    )
    .execute(&db)
    .await
    .unwrap();
    let token = User::log_in(&db, "ada@example.com", "other password", HOME)
        .await
        .unwrap();
    assert!(token.is_some());
    assert!(
        User::log_in(&db, "ada@example.com", PASSWORD, HOME)
            .await
            .unwrap()
            .is_none()
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn an_address_that_is_someones_name_is_refused(db: PgPool) {
    let ada = User::create(&db, "ada", PASSWORD, &[]).await.unwrap();
    let other = User::create(&db, "other", PASSWORD, &[]).await.unwrap();
    sqlx::query!(
        "UPDATE users SET name = 'x@example.com' WHERE id = $1",
        other.0
    )
    .execute(&db)
    .await
    .unwrap();
    assert!(matches!(
        User::set_email(&db, ada, Some("X@example.com")).await,
        Err(Error::EmailTaken(_))
    ));
}
