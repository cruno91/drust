#![allow(clippy::unwrap_used)]

use rustpal_core::{FieldValue, ReservedPaths};
use rustpal_entity::{Content, ContentType, Error, FieldDefinition, Node, SeoSettings, State};
use sqlx::PgPool;

fn field(name: &str, field_type: &str) -> FieldDefinition {
    FieldDefinition {
        name: name.into(),
        label: name.into(),
        field_type: field_type.into(),
        ..Default::default()
    }
}

fn blog(pattern: Option<&str>) -> ContentType {
    ContentType {
        id: "blog".into(),
        label: "Blog".into(),
        fields: vec![field("body", "long_text"), field("topic", "text")],
        path_pattern: pattern.map(str::to_owned),
        ..Default::default()
    }
}

fn post(title: &str) -> Node {
    let mut node = Node::new("blog", None);
    node.title = title.into();
    node.fields
        .insert("body".into(), vec![FieldValue::Text("x".into())]);
    node
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_pattern_with_an_unknown_field_is_refused_when_the_type_is_saved(db: PgPool) {
    let content = Content::new(db).unwrap();
    for pattern in ["/[field:missing]/[title]", "/[field:body]x/[nope]", "blog"] {
        let result = content.create_type(&blog(Some(pattern))).await;
        match result {
            Err(Error::Invalid(errors)) => {
                assert!(errors.contains_key("path_pattern"), "{pattern}")
            }
            other => panic!("{pattern}: {other:?}"),
        }
    }
    content
        .create_type(&blog(Some("/[field:topic]/[title]")))
        .await
        .unwrap();
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn search_settings_must_name_fields_of_the_right_kind(db: PgPool) {
    let content = Content::new(db).unwrap();
    let mut kind = blog(None);
    kind.seo = SeoSettings {
        description_field: Some("topic".into()),
        image_field: Some("body".into()),
        in_sitemap: true,
    };
    let Err(Error::Invalid(errors)) = content.create_type(&kind).await else {
        panic!("accepted");
    };
    assert!(errors.contains_key("seo.image_field"));
    assert!(!errors.contains_key("seo.description_field"));
}

#[test]
fn types_stored_before_patterns_still_load_with_the_sitemap_on() {
    let old = r#"{"id":"a","label":"A","fields":[]}"#;
    let kind: ContentType = serde_json::from_str(old).unwrap();
    assert_eq!(kind.path_pattern, None);
    assert!(kind.seo.in_sitemap);
    let json = serde_json::to_string(&kind).unwrap();
    assert!(
        !json.contains("seo") && !json.contains("path_pattern"),
        "{json}"
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn equal_titles_get_numbers_to_keep_paths_unique(db: PgPool) {
    let content = Content::new(db).unwrap();
    let kind = blog(Some("/blog/[title]"));
    content.create_type(&kind).await.unwrap();
    let mut seen = Vec::new();
    for _ in 0..3 {
        let mut node = post("Ærø café!");
        node.alias = content.pattern_alias(&kind, &node).await.unwrap();
        seen.push(node.alias.clone().unwrap());
        content.save(node, None).await.unwrap();
    }
    assert_eq!(
        seen,
        ["/blog/aero-cafe", "/blog/aero-cafe-2", "/blog/aero-cafe-3"]
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_generated_path_never_lands_on_a_page_of_the_site(db: PgPool) {
    let content = Content::new(db)
        .unwrap()
        .with_reserved_paths(ReservedPaths::new(["/news"]).unwrap());
    let kind = blog(Some("/[title]"));
    content.create_type(&kind).await.unwrap();
    let alias = content.pattern_alias(&kind, &post("News")).await.unwrap();
    assert_eq!(alias.as_deref(), Some("/news-2"));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn regenerating_gives_old_content_new_paths_and_redirects_from_the_old_ones(db: PgPool) {
    let content = Content::new(db).unwrap();
    content.create_type(&blog(None)).await.unwrap();
    let mut with_path = post("First");
    with_path.alias = Some("/hand-made".into());
    content.save(with_path, None).await.unwrap();
    content.save(post("Second"), None).await.unwrap();

    let kind = blog(Some("/blog/[title]"));
    let original = content.content_type("blog").await.unwrap();
    content.update_type(&original, &kind).await.unwrap();

    let missing = content.regenerate_paths(&kind, true, 0).await.unwrap();
    assert_eq!(missing.changed, 1);
    assert!(
        content
            .load_by_alias("/blog/second")
            .await
            .unwrap()
            .is_some()
    );
    assert!(content.load_by_alias("/hand-made").await.unwrap().is_some());

    let all = content.regenerate_paths(&kind, false, 0).await.unwrap();
    assert_eq!((all.changed, all.next), (1, None));
    assert!(
        content
            .load_by_alias("/blog/first")
            .await
            .unwrap()
            .is_some()
    );
    let old = content.redirect_at("/hand-made").await.unwrap().unwrap();
    assert_eq!(old.location, "/blog/first");
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn the_sitemap_lists_published_content_without_noindex(db: PgPool) {
    let content = Content::new(db).unwrap();
    let mut kind = blog(None);
    kind.fields.push(field("meta", "meta"));
    content.create_type(&kind).await.unwrap();
    let save = |title: &str, alias: Option<&str>, published: bool, noindex: bool| {
        let mut node = post(title);
        node.alias = alias.map(str::to_owned);
        node.published = published;
        node.state = if published {
            State::published()
        } else {
            State::draft()
        };
        if noindex {
            let meta = rustpal_core::MetaValue {
                noindex: true,
                ..Default::default()
            };
            node.fields
                .insert("meta".into(), vec![FieldValue::Meta(meta)]);
        }
        node
    };
    let nodes = [
        save("Live", Some("/live"), true, false),
        save("No alias", None, true, false),
        save("Draft", Some("/draft"), false, false),
        save("Hidden", Some("/hidden"), true, true),
    ];
    for node in nodes {
        content.save(node, None).await.unwrap();
    }
    let types = ["blog".to_owned()];
    assert_eq!(content.sitemap_count(&types).await.unwrap(), 2);
    let entries = content.sitemap_entries(&types, 10, 0).await.unwrap();
    let paths: Vec<_> = entries.iter().map(|entry| entry.path.as_str()).collect();
    assert_eq!(paths[0], "/live");
    assert!(paths[1].starts_with("/node/"));
    assert_eq!(
        content.sitemap_entries(&types, 1, 1).await.unwrap().len(),
        1
    );
    assert_eq!(content.sitemap_count(&[]).await.unwrap(), 0);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn publishing_a_waiting_draft_keeps_the_path_that_the_update_gave(db: PgPool) {
    use rustpal_entity::{Transition, Workflow, WorkflowState};
    let state = |id: &str, published: bool| WorkflowState {
        id: id.into(),
        label: id.into(),
        published,
        live: published,
    };
    let transition = |id: &str, from: &[&str], to: &str| Transition {
        id: id.into(),
        label: id.into(),
        from: from.iter().map(|id| (*id).to_owned()).collect(),
        to: to.into(),
    };
    let content = Content::new(db).unwrap();
    content
        .create_workflow(&Workflow {
            id: "review".into(),
            label: "Review".into(),
            initial: "draft".into(),
            states: vec![
                state("draft", false),
                state("review", false),
                state("published", true),
            ],
            transitions: vec![
                transition("edit", &["draft", "review", "published"], "draft"),
                transition("check", &["draft"], "review"),
                transition("approve", &["review"], "published"),
            ],
        })
        .await
        .unwrap();
    let mut kind = blog(None);
    kind.workflow = Some("review".into());
    content.create_type(&kind).await.unwrap();

    let mut first = post("Terms");
    first.state = State::new("draft");
    first.alias = Some("/hand-made".into());
    let id = content.save(first, None).await.unwrap();
    for to in ["review", "published"] {
        let mut next = content
            .latest(content.load(id).await.unwrap().unwrap())
            .await
            .unwrap();
        next.state = State::new(to);
        content.save(next, None).await.unwrap();
    }
    // A draft waits beside the published page, with the same path.
    let mut draft = content
        .latest(content.load(id).await.unwrap().unwrap())
        .await
        .unwrap();
    draft.state = State::new("draft");
    content.save(draft, None).await.unwrap();

    let mut kind = blog(Some("/blog/[title]"));
    kind.workflow = Some("review".into());
    let original = content.content_type("blog").await.unwrap();
    content.update_type(&original, &kind).await.unwrap();
    let done = content.regenerate_paths(&kind, false, 0).await.unwrap();
    assert_eq!(done.changed, 1);

    for to in ["review", "published"] {
        let mut next = content
            .latest(content.load(id).await.unwrap().unwrap())
            .await
            .unwrap();
        assert_eq!(next.alias.as_deref(), Some("/blog/terms"), "before {to}");
        next.state = State::new(to);
        content.save(next, None).await.unwrap();
    }
    assert!(
        content
            .load_by_alias("/blog/terms")
            .await
            .unwrap()
            .is_some()
    );
    assert!(content.load_by_alias("/hand-made").await.unwrap().is_none());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn patterns_cannot_start_where_the_site_answers_itself(db: PgPool) {
    let content = Content::new(db).unwrap();
    for pattern in [
        "/admin/[title]",
        "/user/[title]",
        "/files/[title]",
        "/api/[title]",
    ] {
        let refused = content.create_type(&blog(Some(pattern))).await.unwrap_err();
        assert!(
            matches!(&refused, Error::Invalid(errors) if errors.contains_key("path_pattern")),
            "{pattern}: {refused}"
        );
    }
    content
        .create_type(&blog(Some("/blog/[title]")))
        .await
        .unwrap();
}
