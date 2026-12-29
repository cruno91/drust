#![allow(clippy::unwrap_used)]

use rustpal_core::EntityId;
use rustpal_entity::{Content, Vocabulary};
use rustpal_transfer::{Items, Snapshot, read_folder, write_folder};
use serde_json::{Value, json};
use sqlx::PgPool;

async fn add_view(db: &PgPool, term: EntityId) {
    let view = json!({ "id": "news", "filters": [{ "test": "tagged", "term": term }] });
    sqlx::query("INSERT INTO config (name, data) VALUES ('view.news', $1)")
        .bind(view)
        .execute(db)
        .await
        .unwrap();
}

async fn snapshot(db: &PgPool) -> Snapshot {
    Snapshot::take(&mut db.acquire().await.unwrap())
        .await
        .unwrap()
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn terms_are_exported_by_name(db: PgPool) {
    let content = Content::new(db.clone()).unwrap();
    let tags = Vocabulary {
        id: "tags".into(),
        label: "Tags".into(),
    };
    content.create_vocabulary(&tags).await.unwrap();
    let id = content.add_term(&tags, "Rust").await.unwrap();
    add_view(&db, id).await;

    let exported = snapshot(&db).await;
    let term = &exported.items["view.news"]["filters"][0]["term"];
    assert_eq!(*term, json!({ "vocabulary": "tags", "name": "Rust" }));
    assert!(exported.problems.is_empty());

    // Without the term, the view would list everything.
    content
        .delete_term(&content.term(id).await.unwrap())
        .await
        .unwrap();
    assert_eq!(snapshot(&db).await.problems.len(), 1);
}

#[test]
fn folders_follow_the_site_and_keep_other_files() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path();
    std::fs::write(path.join("package.json"), "{}").unwrap();
    let items = |names: &[&str]| -> Items {
        names
            .iter()
            .map(|name| ((*name).to_owned(), Value::from(1)))
            .collect()
    };
    write_folder(path, &items(&["site", "view.old"])).unwrap();
    write_folder(path, &items(&["site", "view.new"])).unwrap();
    let names: Vec<_> = read_folder(path).unwrap().into_keys().collect();
    assert_eq!(names, ["package", "site", "view.new"]);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn webhooks_and_their_secrets_are_not_exported(db: PgPool) {
    sqlx::query(
        "INSERT INTO webhook (label, url, events, secret)
        VALUES ('Rebuild', 'https://hooks.example/secret-path', '{content.published}', 'sealed')",
    )
    .execute(&db)
    .await
    .unwrap();
    let exported = snapshot(&db).await;
    let text = serde_json::to_string(&exported.items).unwrap();
    assert!(!text.contains("hooks.example") && !text.contains("Rebuild"));
    assert!(!exported.items.keys().any(|name| name.contains("webhook")));
}
