#![allow(clippy::unwrap_used)]

use std::{collections::BTreeMap, sync::Arc};

use rustpal_auth::PermissionRegistry;

use rustpal_core::FieldValue;
use rustpal_entity::{
    Content, ContentType, FieldDefinition, ListOption, Node, State, Vocabulary, config,
};
use rustpal_views::{ExposedFilter, ExposedKind, Filter, Sort, SortBy, View, Views};
use serde_json::json;
use sqlx::PgPool;

fn field(name: &str, field_type: &str) -> FieldDefinition {
    FieldDefinition {
        name: name.into(),
        label: name.into(),
        field_type: field_type.into(),
        multiple: true,
        vocabulary: (field_type == "term").then(|| "tags".to_owned()),
        options: if field_type == "list" {
            vec![
                ListOption {
                    key: "red".into(),
                    label: "Red".into(),
                },
                ListOption {
                    key: "blue".into(),
                    label: "Blue".into(),
                },
            ]
        } else {
            vec![]
        },
        ..Default::default()
    }
}

struct Site {
    content: Arc<Content>,
    views: Views,
}

async fn site(db: &PgPool) -> Site {
    {
        let mut conn = db.acquire().await.unwrap();
        config::put(
            &mut conn,
            "site",
            &json!({"name": "Test", "front_page": null, "search_language": "english"}),
        )
        .await
        .unwrap();
    }
    let content = Arc::new(Content::new(db.clone()).unwrap());
    content
        .create_vocabulary(&Vocabulary {
            id: "tags".into(),
            label: "Tags".into(),
        })
        .await
        .unwrap();
    let kind = ContentType {
        preview_url: None,
        id: "gig".into(),
        label: "Gig".into(),
        workflow: None,
        fields: vec![
            field("body", "long_text"),
            field("tags", "term"),
            field("colour", "list"),
            field("day", "date"),
            field("start", "date_time"),
            field("seats", "integer"),
        ],
        ..Default::default()
    };
    content.create_type(&kind).await.unwrap();
    Site {
        views: Views::new(db.clone(), content.clone()),
        content,
    }
}

impl Site {
    async fn add(&self, title: &str, state: State, fields: &[(&str, FieldValue)]) {
        let mut node = Node::new("gig", None);
        node.title = title.into();
        node.state = state;
        for (name, value) in fields {
            node.fields
                .entry((*name).into())
                .or_default()
                .push(value.clone());
        }
        self.content.save(node, None).await.unwrap();
    }

    async fn titles(&self, view: &View) -> Vec<String> {
        let results = self.views.run(view, 1).await.unwrap();
        results.nodes.into_iter().map(|node| node.title).collect()
    }

    /// The titles after a visitor chose these values.
    async fn chosen(&self, view: &View, values: &[(&str, &str)]) -> Vec<String> {
        let query = values
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        let exposed = self.views.exposed(view, &query).await.unwrap();
        self.titles(&exposed.view).await
    }
}

fn view(filters: Vec<Filter>, exposed: Vec<ExposedFilter>) -> View {
    View {
        id: "gigs".into(),
        label: "Gigs".into(),
        path: "/gigs".into(),
        permission: None,
        content_type: Some("gig".into()),
        filters,
        sort: Sort {
            by: SortBy::Title,
            descending: false,
        },
        page_size: 10,
        display: Default::default(),
        group_by: None,
        exposed,
    }
}

fn exposed(key: &str, kind: ExposedKind) -> ExposedFilter {
    ExposedFilter {
        key: key.into(),
        label: key.into(),
        kind,
    }
}

fn text(text: &str) -> FieldValue {
    FieldValue::Text(text.into())
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_keywords_filter_finds_published_content_only(db: PgPool) {
    let site = site(&db).await;
    site.add(
        "Jazz night",
        State::published(),
        &[("body", text("Playing songs"))],
    )
    .await;
    site.add("Secret jazz", State::draft(), &[]).await;
    site.add("Rock", State::published(), &[]).await;
    let keywords = view(
        vec![Filter::Keywords {
            text: "jazz".into(),
        }],
        vec![],
    );
    assert_eq!(site.titles(&keywords).await, ["Jazz night"]);
    let results = site.views.run(&keywords, 1).await.unwrap();
    assert_eq!(results.total, 1);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn relevance_puts_the_best_match_first_and_needs_keywords(db: PgPool) {
    let site = site(&db).await;
    site.add("Notes", State::published(), &[("body", text("a zebra"))])
        .await;
    site.add("Zebra", State::published(), &[]).await;
    let mut ranked = view(
        vec![Filter::Keywords {
            text: "zebra".into(),
        }],
        vec![],
    );
    ranked.sort = Sort {
        by: SortBy::Relevance,
        descending: true,
    };
    assert_eq!(site.titles(&ranked).await, ["Zebra", "Notes"]);

    ranked.filters.clear();
    let errors = site
        .views
        .check_query(&ranked)
        .await
        .unwrap_err()
        .to_string();
    assert!(errors.contains("filter on words"), "{errors}");
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn exposed_keywords_filter_the_list_and_a_bad_value_changes_nothing(db: PgPool) {
    let site = site(&db).await;
    site.add("Jazz", State::published(), &[]).await;
    site.add("Rock", State::published(), &[]).await;
    let view = view(vec![], vec![exposed("q", ExposedKind::Keywords)]);
    assert_eq!(site.chosen(&view, &[]).await, ["Jazz", "Rock"]);
    assert_eq!(site.chosen(&view, &[("q", "jazz")]).await, ["Jazz"]);
    assert_eq!(site.chosen(&view, &[("q", "   ")]).await, ["Jazz", "Rock"]);
    assert_eq!(site.chosen(&view, &[("q", "&|!:*(")]).await.len(), 2);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn an_exposed_term_filter_lists_only_that_terms_content(db: PgPool) {
    let site = site(&db).await;
    let vocabulary = site.content.vocabulary("tags").await.unwrap();
    let live = site.content.add_term(&vocabulary, "Live").await.unwrap();
    let studio = site.content.add_term(&vocabulary, "Studio").await.unwrap();
    site.add("A", State::published(), &[("tags", FieldValue::Ref(live))])
        .await;
    site.add(
        "B",
        State::published(),
        &[("tags", FieldValue::Ref(studio))],
    )
    .await;
    let view = view(
        vec![],
        vec![exposed(
            "tag",
            ExposedKind::Term {
                vocabulary: "tags".into(),
            },
        )],
    );
    assert_eq!(
        site.chosen(&view, &[("tag", &live.to_string())]).await,
        ["A"]
    );
    assert_eq!(site.chosen(&view, &[("tag", "999999")]).await, ["A", "B"]);
    assert_eq!(site.chosen(&view, &[("tag", "x")]).await, ["A", "B"]);
    let shown = site.views.exposed(&view, &BTreeMap::new()).await.unwrap();
    assert_eq!(shown.controls[0].options.len(), 2);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn exposed_equals_and_ranges_filter_by_fields(db: PgPool) {
    let site = site(&db).await;
    let day = |day: &str| FieldValue::Date(day.into());
    site.add(
        "Early",
        State::published(),
        &[
            ("colour", text("red")),
            ("day", day("2026-01-10")),
            ("seats", FieldValue::Int(5)),
        ],
    )
    .await;
    site.add(
        "Late",
        State::published(),
        &[
            ("colour", text("blue")),
            ("day", day("2026-06-10")),
            ("seats", FieldValue::Int(50)),
        ],
    )
    .await;
    let view = view(
        vec![],
        vec![
            exposed(
                "colour",
                ExposedKind::Equals {
                    field: "colour".into(),
                },
            ),
            exposed(
                "day",
                ExposedKind::Range {
                    field: "day".into(),
                },
            ),
            exposed(
                "seats",
                ExposedKind::Range {
                    field: "seats".into(),
                },
            ),
        ],
    );
    assert_eq!(site.chosen(&view, &[("colour", "blue")]).await, ["Late"]);
    assert_eq!(
        site.chosen(&view, &[("day_from", "2026-03-01")]).await,
        ["Late"]
    );
    assert_eq!(
        site.chosen(&view, &[("day_to", "2026-03-01")]).await,
        ["Early"]
    );
    assert_eq!(site.chosen(&view, &[("seats_from", "10")]).await, ["Late"]);
    // Values that are not dates or numbers are ignored.
    assert_eq!(
        site.chosen(&view, &[("day_from", "soon"), ("seats_to", "many")])
            .await,
        ["Early", "Late"]
    );
    let shown = site.views.exposed(&view, &BTreeMap::new()).await.unwrap();
    assert_eq!(shown.controls[0].options.len(), 2);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn exposed_filters_are_checked_when_the_view_is_saved(db: PgPool) {
    let site = site(&db).await;
    let permissions = PermissionRegistry::default();
    let mut bad = view(
        vec![],
        vec![
            exposed("page", ExposedKind::Keywords),
            exposed("Bad Key", ExposedKind::Keywords),
            exposed(
                "nope",
                ExposedKind::Equals {
                    field: "missing".into(),
                },
            ),
            exposed(
                "tag",
                ExposedKind::Term {
                    vocabulary: "missing".into(),
                },
            ),
        ],
    );
    let errors = site
        .views
        .save(None, &bad, &permissions)
        .await
        .unwrap_err()
        .to_string();
    assert!(errors.contains("no other filter"), "{errors}");
    assert!(errors.contains("lower case"), "{errors}");
    assert!(errors.contains("field of the content type"), "{errors}");
    assert!(errors.contains("vocabulary"), "{errors}");

    bad.exposed = vec![exposed("q", ExposedKind::Keywords)];
    site.views.save(None, &bad, &permissions).await.unwrap();
    assert_eq!(site.views.get("gigs").await.unwrap().exposed.len(), 1);
}

#[test]
fn views_saved_before_exposed_filters_still_load() {
    let old = json!({
        "id": "x", "label": "X", "path": "/x", "permission": null, "content_type": null,
        "filters": [], "sort": {"by": "created", "descending": true}, "page_size": 10
    });
    let view: View = serde_json::from_value(old).unwrap();
    assert!(view.exposed.is_empty());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn relevance_works_with_the_words_that_visitors_type(db: PgPool) {
    let site = site(&db).await;
    site.add("Notes", State::published(), &[("body", text("a zebra"))])
        .await;
    site.add("Zebra", State::published(), &[]).await;
    let mut ranked = view(vec![], vec![exposed("q", ExposedKind::Keywords)]);
    ranked.sort = Sort {
        by: SortBy::Relevance,
        descending: true,
    };
    site.views
        .save(None, &ranked, &PermissionRegistry::default())
        .await
        .unwrap();
    assert_eq!(
        site.chosen(&ranked, &[("q", "zebra")]).await,
        ["Zebra", "Notes"]
    );
    // Without words, there is nothing to rank by.
    assert_eq!(site.chosen(&ranked, &[]).await.len(), 2);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn words_that_say_nothing_do_not_hide_the_list(db: PgPool) {
    let site = site(&db).await;
    site.add("Jazz", State::published(), &[]).await;
    let view = view(vec![], vec![exposed("q", ExposedKind::Keywords)]);
    assert_eq!(site.chosen(&view, &[("q", "&|!:*(")]).await, ["Jazz"]);
    assert_eq!(site.chosen(&view, &[("q", "the")]).await, ["Jazz"]);
}
