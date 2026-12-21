use sqlx::PgPool;

#[sqlx::test]
async fn migrations_can_run_again(pool: PgPool) {
    rustpal_db::MIGRATOR.run(&pool).await.unwrap();
}

#[sqlx::test]
async fn built_in_roles_cannot_become_administrators(pool: PgPool) {
    let result = sqlx::query("UPDATE roles SET is_admin = true WHERE id = 'anonymous'")
        .execute(&pool)
        .await;
    assert!(result.is_err());
}

/// The migrations before the workflows, which is how a site looks before it is
/// updated.
fn before_workflows() -> sqlx::migrate::Migrator {
    let mut migrator = sqlx::migrate::Migrator::DEFAULT;
    migrator.migrations = rustpal_db::MIGRATOR
        .iter()
        .filter(|migration| migration.version <= 16)
        .cloned()
        .collect();
    migrator
}

#[sqlx::test(migrations = false)]
async fn workflows_take_over_what_moderation_did(pool: PgPool) {
    before_workflows().run(&pool).await.unwrap();

    // Content types, roles and content in the shape they have before.
    sqlx::query(
        r#"INSERT INTO config (name, data) VALUES
        ('content_type.article', '{"id":"article","label":"Article","moderated":true,"fields":[]}'),
        ('content_type.page', '{"id":"page","label":"Page","moderated":false,"fields":[]}')"#,
    )
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO roles (id, label) VALUES
        ('writer', 'Writer'), ('boss', 'Boss'), ('reader', 'Reader'), ('owner', 'Owner'),
        ('publisher', 'Publisher')",
    )
    .execute(&pool)
    .await
    .unwrap();
    for (role, permission) in [
        ("writer", "create article content"),
        ("writer", "edit own page content"),
        ("boss", "publish content"),
        ("boss", "archive content"),
        ("boss", "access content"),
        ("reader", "access content"),
        ("reader", "view own unpublished content"),
        ("owner", "publish content"),
        ("owner", "use editorial transition publish"),
        ("publisher", "publish content"),
    ] {
        sqlx::query("INSERT INTO role_permissions (role_id, permission) VALUES ($1, $2)")
            .bind(role)
            .bind(permission)
            .execute(&pool)
            .await
            .unwrap();
    }
    for (state, published) in [
        ("draft", false),
        ("review", false),
        ("published", true),
        ("archived", false),
    ] {
        let entity: i64 = sqlx::query_scalar(
            "INSERT INTO entity (entity_type, bundle) VALUES ('node', 'article') RETURNING id",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        let revision: i64 =
            sqlx::query_scalar("INSERT INTO revision (entity_id) VALUES ($1) RETURNING id")
                .bind(entity)
                .fetch_one(&pool)
                .await
                .unwrap();
        sqlx::query(
            "INSERT INTO revision_translation (revision_id, langcode, title, state, fields)
            VALUES ($1, 'en', $2, $3, '{}')",
        )
        .bind(revision)
        .bind(state)
        .bind(state)
        .execute(&pool)
        .await
        .unwrap();
        let generated: bool =
            sqlx::query_scalar("SELECT published FROM revision_translation WHERE revision_id = $1")
                .bind(revision)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(generated, published, "{state} before the update");
    }

    sqlx::query(
        "UPDATE entity SET
            current_revision = (SELECT id FROM revision WHERE entity_id = entity.id),
            latest_revision = (SELECT id FROM revision WHERE entity_id = entity.id)",
    )
    .execute(&pool)
    .await
    .unwrap();
    // A published page with a newer draft waiting: its current and latest
    // versions differ.
    let (entity, current): (i64, i64) = sqlx::query_as(
        "SELECT entity.id, current_revision FROM entity
        JOIN revision_translation ON revision_id = current_revision
        WHERE state = 'published'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    let waiting: i64 =
        sqlx::query_scalar("INSERT INTO revision (entity_id) VALUES ($1) RETURNING id")
            .bind(entity)
            .fetch_one(&pool)
            .await
            .unwrap();
    sqlx::query(
        "INSERT INTO revision_translation (revision_id, langcode, title, state, fields)
        VALUES ($1, 'en', 'Waiting', 'review', '{}')",
    )
    .bind(waiting)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("UPDATE entity SET latest_revision = $2 WHERE id = $1")
        .bind(entity)
        .bind(waiting)
        .execute(&pool)
        .await
        .unwrap();

    rustpal_db::MIGRATOR.run(&pool).await.unwrap();

    // The draft still waits, and only the live version is published.
    let (now_current, latest): (i64, i64) =
        sqlx::query_as("SELECT current_revision, latest_revision FROM entity WHERE id = $1")
            .bind(entity)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!((now_current, latest), (current, waiting));
    let flags: Vec<(i64, bool)> = sqlx::query_as(
        "SELECT revision_id, published FROM revision_translation
        WHERE revision_id IN ($1, $2) ORDER BY revision_id",
    )
    .bind(current)
    .bind(waiting)
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(flags, [(current, true), (waiting, false)]);

    // The editorial workflow exists and has what moderation had.
    let editorial: serde_json::Value =
        sqlx::query_scalar("SELECT data FROM config WHERE name = 'workflow.editorial'")
            .fetch_one(&pool)
            .await
            .unwrap();
    let ids = |key: &str| -> Vec<String> {
        editorial[key]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["id"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(ids("states"), ["draft", "review", "published", "archived"]);
    assert_eq!(
        ids("transitions"),
        [
            "create_draft",
            "submit",
            "send_back",
            "publish",
            "archive",
            "restore"
        ]
    );

    // Moderated content types name the workflow, and the others have none.
    let types: Vec<(String, serde_json::Value)> = sqlx::query_as(
        "SELECT name, data FROM config WHERE name LIKE 'content_type.%' ORDER BY name",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(types[0].1["workflow"], "editorial");
    assert!(types[0].1.get("moderated").is_none());
    assert!(types[1].1.get("workflow").is_none() && types[1].1.get("moderated").is_none());

    // Each version is as published as it was.
    let versions: Vec<(String, bool)> = sqlx::query_as(
        "SELECT state, published FROM revision_translation
            WHERE title <> 'Waiting' ORDER BY revision_id",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        versions,
        [
            ("draft".to_owned(), false),
            ("review".to_owned(), false),
            ("published".to_owned(), true),
            ("archived".to_owned(), false),
        ]
    );
    // A state of a custom workflow can be stored, and published is not worked out.
    let revision: i64 = sqlx::query_scalar("SELECT min(revision_id) FROM revision_translation")
        .fetch_one(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE revision_translation SET state = 'legal_review', published = true WHERE revision_id = $1")
        .bind(revision)
        .execute(&pool)
        .await
        .unwrap();

    // Permissions: editing allows the transitions that editing allowed, and
    // publishing and archiving have theirs.
    let granted = async |role: &str| -> Vec<String> {
        sqlx::query_scalar(
            "SELECT permission FROM role_permissions WHERE role_id = $1 ORDER BY permission",
        )
        .bind(role)
        .fetch_all(&pool)
        .await
        .unwrap()
    };
    let editing = |first: &str| {
        let mut permissions = vec![
            first.to_owned(),
            "use editorial transition create_draft".to_owned(),
            "use editorial transition restore".to_owned(),
            "use editorial transition send_back".to_owned(),
            "use editorial transition submit".to_owned(),
        ];
        permissions.sort();
        permissions
    };
    assert_eq!(granted("writer").await, {
        let mut all = editing("create article content");
        all.push("edit own page content".to_owned());
        all.sort();
        all
    });
    assert_eq!(
        granted("boss").await,
        [
            "access content",
            "use editorial transition archive",
            "use editorial transition create_draft",
            "use editorial transition publish",
            "use editorial transition send_back",
        ]
    );
    assert_eq!(
        granted("reader").await,
        ["access content", "view own unpublished content"]
    );
    // Publishing alone gives the right to publish and to send content back.
    assert_eq!(
        granted("publisher").await,
        [
            "use editorial transition create_draft",
            "use editorial transition publish",
            "use editorial transition send_back",
        ]
    );
    // Having both the old and the new permission is not a problem.
    assert_eq!(
        granted("owner").await,
        [
            "use editorial transition create_draft",
            "use editorial transition publish",
            "use editorial transition send_back",
        ]
    );
}
