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
