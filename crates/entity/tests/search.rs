#![allow(clippy::unwrap_used)]

use rustpal_core::FieldValue;
use rustpal_entity::{
    Content, ContentType, FieldDefinition, ListOption, Node, SearchQuery, State, Vocabulary,
    config, search_counts,
};
use serde_json::json;
use sqlx::PgPool;

fn field(name: &str, field_type: &str) -> FieldDefinition {
    FieldDefinition {
        name: name.into(),
        label: name.into(),
        field_type: field_type.into(),
        required: false,
        multiple: true,
        vocabulary: (field_type == "term").then(|| "tags".to_owned()),
        options: if field_type == "list" {
            vec![ListOption {
                key: "big".into(),
                label: "Enormous".into(),
            }]
        } else {
            vec![]
        },
        ..Default::default()
    }
}

fn article(moderated: bool) -> ContentType {
    ContentType {
        id: "article".into(),
        label: "Article".into(),
        workflow: moderated.then(|| "editorial".to_owned()),
        fields: vec![
            field("body", "long_text"),
            field("rich", "rich_text"),
            field("tags", "term"),
            field("size", "list"),
        ],
    }
}

async fn content(db: &PgPool, language: &str, moderated: bool) -> Content {
    {
        let mut conn = db.acquire().await.unwrap();
        config::put(
            &mut conn,
            "site",
            &json!({"name": "Test", "front_page": null, "search_language": language}),
        )
        .await
        .unwrap();
    }
    let content = Content::new(db.clone()).unwrap();
    content
        .create_vocabulary(&Vocabulary {
            id: "tags".into(),
            label: "Tags".into(),
        })
        .await
        .unwrap();
    content.create_type(&article(moderated)).await.unwrap();
    content
}

fn node(title: &str, body: &str) -> Node {
    let mut node = Node::new("article", None);
    node.title = title.into();
    node.state = State::published();
    node.fields
        .insert("body".into(), vec![FieldValue::Text(body.into())]);
    node
}

async fn find(content: &Content, text: &str) -> Vec<String> {
    let query = SearchQuery {
        text: text.into(),
        ..Default::default()
    };
    let page = content.search_published(&query).await.unwrap();
    assert_eq!(page.total, i64::try_from(page.hits.len()).unwrap());
    page.hits.into_iter().map(|hit| hit.node.title).collect()
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn english_search_finds_other_forms_of_a_word(db: PgPool) {
    let content = content(&db, "english", false).await;
    content
        .save(node("Morning", "He was running home"), None)
        .await
        .unwrap();
    assert_eq!(find(&content, "run").await, ["Morning"]);
    assert_eq!(find(&content, "walk").await, Vec::<String>::new());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn simple_search_does_not_cut_words_short(db: PgPool) {
    let content = content(&db, "simple", false).await;
    content
        .save(node("Morning", "He was running home"), None)
        .await
        .unwrap();
    assert!(find(&content, "run").await.is_empty());
    assert_eq!(find(&content, "running").await, ["Morning"]);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn drafts_are_not_found(db: PgPool) {
    let content = content(&db, "english", false).await;
    let mut draft = node("Secret", "hidden words");
    draft.state = State::draft();
    content.save(draft, None).await.unwrap();
    assert!(find(&content, "hidden").await.is_empty());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_draft_beside_the_live_page_is_not_found_but_the_live_text_is(db: PgPool) {
    let content = content(&db, "english", true).await;
    let id = content.save(node("Live", "oldword"), None).await.unwrap();
    let live = content.load(id).await.unwrap().unwrap();
    let mut draft = content.latest(live).await.unwrap();
    draft.state = State::draft();
    draft.title = "Newer".into();
    draft
        .fields
        .insert("body".into(), vec![FieldValue::Text("newword".into())]);
    content.save(draft, None).await.unwrap();
    assert_eq!(find(&content, "oldword").await, ["Live"]);
    assert!(find(&content, "newword").await.is_empty());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn unpublishing_and_deleting_remove_the_hit(db: PgPool) {
    let content = content(&db, "english", true).await;
    let id = content.save(node("Live", "findme"), None).await.unwrap();
    assert_eq!(find(&content, "findme").await, ["Live"]);
    let live = content.load(id).await.unwrap().unwrap();
    let mut archived = content.latest(live).await.unwrap();
    archived.state = State::new("archived");
    content.save(archived, None).await.unwrap();
    assert!(find(&content, "findme").await.is_empty());

    let id = content.save(node("Other", "findme"), None).await.unwrap();
    let other = content.load(id).await.unwrap().unwrap();
    assert_eq!(find(&content, "findme").await, ["Other"]);
    content.delete(&other).await.unwrap();
    assert!(find(&content, "findme").await.is_empty());
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM search_index")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_stale_index_row_never_shows_content_that_is_offline(db: PgPool) {
    let content = content(&db, "english", false).await;
    content.save(node("Live", "findme"), None).await.unwrap();
    // Offline without the index being told, as if an update was missed.
    sqlx::query("UPDATE revision_translation SET published = false")
        .execute(&db)
        .await
        .unwrap();
    assert!(find(&content, "findme").await.is_empty());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn term_names_and_list_labels_are_searchable_and_renaming_reindexes(db: PgPool) {
    let content = content(&db, "simple", false).await;
    let vocabulary = content.vocabulary("tags").await.unwrap();
    let term = content.add_term(&vocabulary, "Volcano").await.unwrap();
    let mut tagged = node("Trip", "nothing here");
    tagged
        .fields
        .insert("tags".into(), vec![FieldValue::Ref(term)]);
    tagged
        .fields
        .insert("size".into(), vec![FieldValue::Text("big".into())]);
    content.save(tagged, None).await.unwrap();
    assert_eq!(find(&content, "volcano").await, ["Trip"]);
    assert_eq!(find(&content, "enormous").await, ["Trip"]);

    let term = content.term(term).await.unwrap();
    content.rename_term(&term, "Glacier").await.unwrap();
    // The change waits for the job.
    assert_eq!(find(&content, "volcano").await, ["Trip"]);
    assert!(content.reindex_batch(0).await.unwrap().is_none());
    assert!(find(&content, "volcano").await.is_empty());
    assert_eq!(find(&content, "glacier").await, ["Trip"]);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn title_matches_rank_above_text_matches(db: PgPool) {
    let content = content(&db, "english", false).await;
    content
        .save(node("Notes", "all about zebras and more zebras"), None)
        .await
        .unwrap();
    content.save(node("Zebra", "stripes"), None).await.unwrap();
    assert_eq!(find(&content, "zebra").await, ["Zebra", "Notes"]);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn phrases_and_excluded_words_work(db: PgPool) {
    let content = content(&db, "simple", false).await;
    content
        .save(node("One", "red apple pie"), None)
        .await
        .unwrap();
    content
        .save(node("Two", "apple red tart"), None)
        .await
        .unwrap();
    assert_eq!(find(&content, "\"red apple\"").await, ["One"]);
    assert_eq!(find(&content, "apple -pie").await, ["Two"]);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn snippets_are_escaped_and_marked(db: PgPool) {
    let content = content(&db, "simple", false).await;
    let mut rich = node("Page", "");
    rich.fields.insert(
        "rich".into(),
        vec![FieldValue::Html(
            "<p>Use the &lt;script&gt;alert(1)&lt;/script&gt; tag in a needle</p>"
                .to_owned()
                .into(),
        )],
    );
    content.save(rich, None).await.unwrap();
    let query = SearchQuery {
        text: "needle".into(),
        ..Default::default()
    };
    let page = content.search_published(&query).await.unwrap();
    let snippet = &page.hits[0].snippet;
    assert!(snippet.contains("<mark>needle</mark>"), "{snippet}");
    assert!(!snippet.contains("<script>"), "{snippet}");
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn the_reindex_job_indexes_content_from_before_the_index(db: PgPool) {
    let content = content(&db, "english", false).await;
    for index in 0..3 {
        content
            .save(node(&format!("Old {index}"), "ancient"), None)
            .await
            .unwrap();
    }
    sqlx::query("DELETE FROM search_index")
        .execute(&db)
        .await
        .unwrap();
    assert!(find(&content, "ancient").await.is_empty());
    assert_eq!(search_counts(&db).await.unwrap(), (3, 0));
    assert!(content.reindex_batch(0).await.unwrap().is_none());
    assert_eq!(find(&content, "ancient").await.len(), 3);
    assert_eq!(search_counts(&db).await.unwrap(), (3, 3));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn searching_can_be_limited_to_types_and_paged(db: PgPool) {
    let content = content(&db, "simple", false).await;
    for index in 0..25 {
        content
            .save(node(&format!("Item {index}"), "common"), None)
            .await
            .unwrap();
    }
    let mut query = SearchQuery {
        text: "common".into(),
        page: 2,
        ..Default::default()
    };
    let page = content.search_published(&query).await.unwrap();
    assert_eq!((page.total, page.pages, page.hits.len()), (25, 2, 5));
    query.page = 3;
    assert!(
        content
            .search_published(&query)
            .await
            .unwrap()
            .hits
            .is_empty()
    );
    query.page = 1;
    query.types = vec!["missing".into()];
    assert_eq!(content.search_published(&query).await.unwrap().total, 0);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn changing_a_content_type_asks_for_a_reindex(db: PgPool) {
    let content = content(&db, "simple", false).await;
    let before: i64 = sqlx::query_scalar("SELECT count(*) FROM jobs WHERE kind = 'search.reindex'")
        .fetch_one(&db)
        .await
        .unwrap();
    let original = article(false);
    let mut changed = original.clone();
    changed.label = "Story".into();
    content.update_type(&original, &changed).await.unwrap();
    content.update_type(&changed, &original).await.unwrap();
    let after: i64 = sqlx::query_scalar("SELECT count(*) FROM jobs WHERE kind = 'search.reindex'")
        .fetch_one(&db)
        .await
        .unwrap();
    // One that has not started is enough.
    assert_eq!((before, after), (0, 1));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn snippets_come_from_the_text_and_do_not_repeat_the_title(db: PgPool) {
    let content = content(&db, "simple", false).await;
    content
        .save(node("Zebra crossing", "Some words about roads"), None)
        .await
        .unwrap();
    let query = SearchQuery {
        text: "zebra".into(),
        ..Default::default()
    };
    let page = content.search_published(&query).await.unwrap();
    assert_eq!(page.hits.len(), 1);
    assert!(!page.hits[0].snippet.contains("Zebra"));
}
