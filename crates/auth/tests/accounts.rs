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

async fn register(db: &PgPool, name: &str, email: &str) -> rustpal_auth::UserId {
    User::create_with(
        db,
        NewUser {
            name,
            email: Some(email),
            password: &User::unusable_password(),
            roles: &[],
            active: false,
            unverified: true,
        },
    )
    .await
    .unwrap()
}

/// Registers, follows the link and chooses a password.
async fn confirmed(db: &PgPool, name: &str, approval: bool) -> rustpal_auth::UserId {
    let id = register(db, name, &format!("{name}@example.com")).await;
    let token = AccountLink::create(db, id, Purpose::Verify).await.unwrap();
    let choose = User::verify(db, &token).await.unwrap().unwrap();
    let id = AccountLink::redeem(db, &choose, Purpose::Reset)
        .await
        .unwrap()
        .unwrap();
    User::reset_password(db, id, PASSWORD).await.unwrap();
    User::finish_signup(db, id, approval).await.unwrap();
    id
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn confirming_leads_to_choosing_a_password_before_the_account_works(db: PgPool) {
    for (approval, name) in [(false, "ada"), (true, "bob")] {
        let id = register(&db, name, &format!("{name}@example.com")).await;
        let token = AccountLink::create(&db, id, Purpose::Verify).await.unwrap();
        let choose = User::verify(&db, &token).await.unwrap().unwrap();
        assert!(
            User::verify(&db, &token).await.unwrap().is_none(),
            "used up"
        );
        assert!(
            User::log_in(&db, name, PASSWORD, HOME)
                .await
                .unwrap()
                .is_none(),
            "no password yet"
        );
        let (owner, signing_up) = User::link_owner(&db, &choose, Purpose::Reset)
            .await
            .unwrap()
            .unwrap();
        assert_eq!((owner.as_str(), signing_up), (name, true));

        AccountLink::redeem(&db, &choose, Purpose::Reset)
            .await
            .unwrap();
        User::reset_password(&db, id, PASSWORD).await.unwrap();
        let expected = if approval {
            Verified::AwaitingApproval
        } else {
            Verified::Active
        };
        assert_eq!(
            User::finish_signup(&db, id, approval).await.unwrap(),
            Some(expected)
        );
        assert_eq!(
            User::log_in(&db, name, PASSWORD, HOME)
                .await
                .unwrap()
                .is_some(),
            !approval
        );
        assert_eq!(User::finish_signup(&db, id, approval).await.unwrap(), None);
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
async fn registering_again_replaces_an_account_that_was_never_confirmed(db: PgPool) {
    let first = register(&db, "mallory", "vic@example.com").await;
    let token = AccountLink::create(&db, first, Purpose::Verify)
        .await
        .unwrap();
    let second = register(&db, "vic", "VIC@example.com").await;
    assert_ne!(first, second);
    let names: Vec<_> = User::list(&db)
        .await
        .unwrap()
        .into_iter()
        .map(|u| u.name)
        .collect();
    assert_eq!(names, ["vic"]);
    assert!(User::verify(&db, &token).await.unwrap().is_none());

    // A confirmed account is never replaced.
    let ada = confirmed(&db, "ada", false).await;
    let again = User::create_with(
        &db,
        NewUser {
            name: "other",
            email: Some("ada@example.com"),
            password: &User::unusable_password(),
            roles: &[],
            active: false,
            unverified: true,
        },
    )
    .await;
    assert!(matches!(again, Err(Error::EmailTaken(_))));
    assert!(User::list(&db).await.unwrap().iter().any(|u| u.id == ada));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn an_unconfirmed_account_does_not_keep_its_address_from_a_member(db: PgPool) {
    register(&db, "mallory", "bob@example.com").await;
    let bob = user_with_email(&db, "bob", "old@example.com").await;
    let change = User::start_email_change(&db, bob, PASSWORD, "bob@example.com")
        .await
        .unwrap();
    let rustpal_auth::EmailChange::Link { token, .. } = change else {
        panic!("{change:?}");
    };
    let (_, new, name) = User::confirm_email(&db, &token).await.unwrap().unwrap();
    assert_eq!(new, "bob@example.com");
    assert_eq!(name, "bob");
    let names: Vec<_> = User::list(&db)
        .await
        .unwrap()
        .into_iter()
        .map(|u| u.name)
        .collect();
    assert_eq!(names, ["bob"]);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_blocked_person_is_not_activated_by_an_old_link(db: PgPool) {
    let id = user_with_email(&db, "ada", "ada@example.com").await;
    let token = AccountLink::create(&db, id, Purpose::Verify).await.unwrap();
    User::set_active(&db, id, false).await.unwrap();
    assert_eq!(User::verify(&db, &token).await.unwrap(), None);
    assert!(
        User::log_in(&db, "ada", PASSWORD, HOME)
            .await
            .unwrap()
            .is_none()
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn blocking_a_waiting_account_rejects_it(db: PgPool) {
    let id = confirmed(&db, "eve", true).await;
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
    let id = register(&db, "eve", "eve@example.com").await;
    let token = AccountLink::create(&db, id, Purpose::Verify).await.unwrap();
    User::set_active(&db, id, false).await.unwrap();
    assert!(
        !AccountLink::check(&db, &token, Purpose::Verify)
            .await
            .unwrap()
    );
    assert_eq!(User::verify(&db, &token).await.unwrap(), None);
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

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_pending_email_change_does_not_survive_a_reset_or_a_new_password(db: PgPool) {
    for reset in [true, false] {
        let name = if reset { "ada" } else { "bob" };
        let id = user_with_email(&db, name, &format!("{name}@example.com")).await;
        let session = User::log_in(&db, name, PASSWORD, HOME)
            .await
            .unwrap()
            .unwrap();
        let change = User::start_email_change(&db, id, PASSWORD, "thief@example.com")
            .await
            .unwrap();
        let rustpal_auth::EmailChange::Link { token, .. } = change else {
            panic!("{change:?}");
        };
        if reset {
            User::reset_password(&db, id, "a new password")
                .await
                .unwrap();
        } else {
            User::change_password(&db, id, PASSWORD, "a new password", &session)
                .await
                .unwrap();
        }
        assert!(User::confirm_email(&db, &token).await.unwrap().is_none());
        assert_eq!(
            User::profile(&db, id).await.unwrap().0.as_deref(),
            Some(format!("{name}@example.com").as_str())
        );
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_blocked_account_does_not_change_its_address(db: PgPool) {
    let id = user_with_email(&db, "ada", "ada@example.com").await;
    let change = User::start_email_change(&db, id, PASSWORD, "new@example.com")
        .await
        .unwrap();
    let rustpal_auth::EmailChange::Link { token, .. } = change else {
        panic!("{change:?}");
    };
    // A link made after the block, which blocking cannot have deleted.
    User::set_active(&db, id, false).await.unwrap();
    let late = AccountLink::create_with(&db, id, Purpose::Email, Some("new@example.com"))
        .await
        .unwrap();
    assert!(User::confirm_email(&db, &token).await.unwrap().is_none());
    assert!(User::confirm_email(&db, &late).await.unwrap().is_none());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn roles_cannot_be_given_before_the_account_is_confirmed(db: PgPool) {
    let editor = rustpal_auth::RoleId::new("editor").unwrap();
    rustpal_auth::Roles::update(&db, |roles| {
        roles.add(rustpal_auth::Role::new(editor.clone(), "Editor"))
    })
    .await
    .unwrap();
    let id = register(&db, "eve", "eve@example.com").await;
    let result = User::set_roles(&db, id, std::slice::from_ref(&editor)).await;
    assert!(matches!(result, Err(Error::Unconfirmed)));

    let ada = confirmed(&db, "ada", false).await;
    User::set_roles(&db, ada, &[editor]).await.unwrap();
}

async fn count(db: &PgPool, table: &'static str) -> i64 {
    sqlx::query_scalar(match table {
        "users" => "SELECT count(*) FROM users",
        "sessions" => "SELECT count(*) FROM sessions",
        "api_token" => "SELECT count(*) FROM api_token",
        "account_links" => "SELECT count(*) FROM account_links",
        _ => "SELECT count(*) FROM jobs",
    })
    .fetch_one(db)
    .await
    .unwrap()
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn deleting_an_account_removes_its_sessions_tokens_links_and_waiting_email(db: PgPool) {
    let ann = user_with_email(&db, "ann", "ann@example.com").await;
    let bob = user_with_email(&db, "bob", "bob@example.com").await;
    for name in ["ann", "bob"] {
        User::log_in(&db, name, PASSWORD, HOME).await.unwrap();
    }
    rustpal_auth::ApiToken::create(&db, ann, "ci", true, 30)
        .await
        .unwrap();
    AccountLink::create(&db, ann, Purpose::Reset).await.unwrap();
    for to in ["Ann@example.com", "bob@example.com"] {
        sqlx::query("INSERT INTO jobs (kind, payload) VALUES ('send_email', $1)")
            .bind(json!({ "to": to, "subject": "s", "text": "t" }))
            .execute(&db)
            .await
            .unwrap();
    }
    sqlx::query("INSERT INTO entity (entity_type, bundle, owner_id) VALUES ('node', 'page', $1)")
        .bind(ann.0)
        .execute(&db)
        .await
        .unwrap();

    let mut tx = db.begin().await.unwrap();
    User::delete(&mut tx, ann).await.unwrap();
    tx.commit().await.unwrap();

    assert_eq!(count(&db, "users").await, 1);
    assert_eq!(count(&db, "sessions").await, 1);
    assert_eq!(count(&db, "api_token").await, 0);
    assert_eq!(count(&db, "account_links").await, 0);
    assert_eq!(count(&db, "jobs").await, 1);
    // What the person owned stays, with no owner.
    let owner: Option<i64> = sqlx::query_scalar("SELECT owner_id FROM entity")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(owner, None);
    assert!(User::summary(&db, bob).await.unwrap().is_some());
}

async fn administrator(db: &PgPool, name: &str) -> rustpal_auth::UserId {
    sqlx::query("INSERT INTO roles (id, label, is_admin) VALUES ('boss', 'Boss', true) ON CONFLICT DO NOTHING")
        .execute(db)
        .await
        .unwrap();
    let boss = rustpal_auth::RoleId::new("boss").unwrap();
    User::create(db, name, PASSWORD, &[boss]).await.unwrap()
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn the_only_administrator_cannot_be_deleted(db: PgPool) {
    let first = administrator(&db, "first").await;
    let mut tx = db.begin().await.unwrap();
    let result = User::delete(&mut tx, first).await;
    assert!(matches!(result, Err(Error::LastAdministrator)));
    drop(tx);
    let second = administrator(&db, "second").await;
    let mut tx = db.begin().await.unwrap();
    User::delete(&mut tx, first).await.unwrap();
    assert!(matches!(
        User::delete(&mut tx, second).await,
        Err(Error::LastAdministrator)
    ));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn closing_an_account_needs_the_password(db: PgPool) {
    let ann = user_with_email(&db, "ann", "ann@example.com").await;
    assert!(matches!(
        User::close(&db, ann, "wrong password").await,
        Err(Error::WrongPassword)
    ));
    assert_eq!(count(&db, "users").await, 1);
    User::close(&db, ann, PASSWORD).await.unwrap();
    assert_eq!(count(&db, "users").await, 0);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn people_are_found_by_part_of_a_name_or_address_and_paged(db: PgPool) {
    for (name, email) in [
        ("ann", "ann@example.com"),
        ("anna_b", "b@example.org"),
        ("bob", "bob@example.com"),
    ] {
        user_with_email(&db, name, email).await;
    }
    let (found, total) = User::find(&db, "ANN", 0, 10).await.unwrap();
    assert_eq!((found.len(), total), (2, 2));
    let (found, _) = User::find(&db, "example.org", 0, 10).await.unwrap();
    assert_eq!(found[0].name, "anna_b");
    // `_` and `%` are plain characters, not wildcards.
    assert_eq!(User::find(&db, "an_a", 0, 10).await.unwrap().1, 0);
    assert_eq!(User::find(&db, "%", 0, 10).await.unwrap().1, 0);
    let (page, total) = User::find(&db, "", 2, 2).await.unwrap();
    assert_eq!((page.len(), total), (1, 3));
    assert_eq!(page[0].name, "bob");
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn deleting_an_account_also_removes_mail_to_an_address_it_had_not_confirmed(db: PgPool) {
    let ann = user_with_email(&db, "ann", "ann@example.com").await;
    AccountLink::create_with(&db, ann, Purpose::Email, Some("New@example.com"))
        .await
        .unwrap();
    for to in ["new@example.com", "other@example.com"] {
        sqlx::query("INSERT INTO jobs (kind, payload) VALUES ('send_email', $1)")
            .bind(json!({ "to": to, "subject": "s", "text": "t" }))
            .execute(&db)
            .await
            .unwrap();
    }
    let mut tx = db.begin().await.unwrap();
    User::delete(&mut tx, ann).await.unwrap();
    tx.commit().await.unwrap();
    let left: Vec<String> = sqlx::query_scalar("SELECT payload->>'to' FROM jobs")
        .fetch_all(&db)
        .await
        .unwrap();
    assert_eq!(left, ["other@example.com"]);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn everyone_waiting_for_approval_is_listed_whatever_their_name(db: PgPool) {
    for number in 0..5 {
        user_with_email(
            &db,
            &format!("a{number}"),
            &format!("a{number}@example.com"),
        )
        .await;
    }
    sqlx::query("INSERT INTO users (name, password_hash, active, signup) VALUES ('zoe', 'x', true, 'pending')")
        .execute(&db)
        .await
        .unwrap();
    let (waiting, total) = User::waiting(&db, 3).await.unwrap();
    assert_eq!((waiting.len(), total), (1, 1));
    assert_eq!(waiting[0].name, "zoe");
    assert!(waiting[0].awaiting_approval);
}
