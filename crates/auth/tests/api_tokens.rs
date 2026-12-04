#![allow(clippy::unwrap_used)]

use rustpal_auth::{ApiToken, Error, Role, RoleId, Roles, User};
use sqlx::PgPool;

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn tokens_work_until_they_end(db: PgPool) {
    let editor = RoleId::new("editor").unwrap();
    Roles::update(&db, |roles| roles.add(Role::new(editor.clone(), "Editor")))
        .await
        .unwrap();
    let ada = User::create(&db, "ada", "correct horse", std::slice::from_ref(&editor))
        .await
        .unwrap();
    let grace = User::create(&db, "grace", "correct horse", &[])
        .await
        .unwrap();
    let token = ApiToken::create(&db, ada, " Website ", true, 30)
        .await
        .unwrap();

    let (user, read_only) = ApiToken::authenticate(&db, &token).await.unwrap().unwrap();
    assert!(read_only && user.account.id() == Some(ada));
    assert!(user.account.roles().contains(&editor));
    assert_eq!(
        ApiToken::authenticate(&db, "rustpal_made_up")
            .await
            .unwrap(),
        None
    );

    let listed = ApiToken::list(&db, ada).await.unwrap();
    assert!(listed[0].name == "Website" && listed[0].last_used.is_some());
    assert!(ApiToken::list(&db, grace).await.unwrap().is_empty());
    // Only its owner can delete it.
    ApiToken::delete(&db, grace, listed[0].id).await.unwrap();
    User::set_active(&db, ada, false).await.unwrap();
    assert_eq!(ApiToken::authenticate(&db, &token).await.unwrap(), None);
    User::set_active(&db, ada, true).await.unwrap();
    assert!(ApiToken::authenticate(&db, &token).await.unwrap().is_some());
    sqlx::query("UPDATE api_token SET expires_at = now()")
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(ApiToken::authenticate(&db, &token).await.unwrap(), None);

    ApiToken::delete(&db, ada, listed[0].id).await.unwrap();
    assert!(ApiToken::list(&db, ada).await.unwrap().is_empty());
    let forever = ApiToken::create(&db, ada, "x", true, 100_000).await;
    assert!(matches!(forever, Err(Error::TokenLifetime)));
}
