#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use rustpal_auth::PermissionRegistry;
use rustpal_core::{EntityId, FieldValue};
use rustpal_entity::{Content, ContentType, Error, FieldDefinition, Node, State, Vocabulary};
use rustpal_views::{Bound, Filter, Sort, SortBy, View, Views};
use sqlx::PgPool;

fn event() -> ContentType {
    let field = |name: &str, field_type: &str, vocabulary: Option<&str>| FieldDefinition {
        name: name.into(),
        label: name.into(),
        field_type: field_type.into(),
        required: false,
        multiple: true,
        vocabulary: vocabulary.map(Into::into),
        options: vec![],
        content_types: vec![],
        image_style: None,
    };
    ContentType {
        preview_url: None,
        workflow: None,
        id: "event".into(),
        label: "Event".into(),
        fields: vec![
            field("place", "text", None),
            field("seats", "integer", None),
            field("free", "boolean", None),
            field("tags", "term", Some("tags")),
        ],
        ..Default::default()
    }
}

struct Site {
    content: Arc<Content>,
    views: Views,
}

impl Site {
    async fn new(db: &PgPool) -> Self {
        let content = Arc::new(Content::new(db.clone()).unwrap());
        content.create_vocabulary(&tags()).await.unwrap();
        content.create_type(&event()).await.unwrap();
        Self {
            views: Views::new(db.clone(), content.clone()),
            content,
        }
    }

    async fn add(&self, title: &str, fields: &[(&str, FieldValue)]) -> EntityId {
        let mut node = Node::new("event", None);
        node.title = title.into();
        node.state = State::published();
        for (name, value) in fields {
            node.fields
                .entry((*name).into())
                .or_default()
                .push(value.clone());
        }
        self.content.save(node, None).await.unwrap()
    }

    async fn titles(&self, view: &View) -> Vec<String> {
        let results = self.views.run(view, 1).await.unwrap();
        results.nodes.into_iter().map(|node| node.title).collect()
    }
}

fn tags() -> Vocabulary {
    Vocabulary {
        id: "tags".into(),
        label: "Tags".into(),
    }
}

fn text(text: &str) -> FieldValue {
    FieldValue::Text(text.into())
}

fn view(filters: Vec<Filter>) -> View {
    View {
        id: "events".into(),
        label: "Events".into(),
        path: "/events".into(),
        permission: None,
        content_type: Some("event".into()),
        filters,
        sort: Sort {
            by: SortBy::Title,
            descending: false,
        },
        page_size: 10,
        display: Default::default(),
        group_by: None,
        exposed: vec![],
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn filters_narrow_the_list(db: PgPool) {
    let site = Site::new(&db).await;
    let rust = site.content.add_term(&tags(), "Rust").await.unwrap();
    site.add(
        "Autumn meetup",
        &[
            ("place", text("Oslo library")),
            ("place", text("Online")),
            ("seats", FieldValue::Int(9)),
            ("tags", FieldValue::Ref(rust)),
        ],
    )
    .await;
    site.add(
        "Big conference",
        &[
            ("place", text("Bergen")),
            ("seats", FieldValue::Int(100)),
            ("free", FieldValue::Bool(true)),
        ],
    )
    .await;
    site.add("Coffee", &[]).await;

    let field = |name: &str| name.to_owned();
    for (filter, expected) in [
        (Filter::Tagged { term: rust }, vec!["Autumn meetup"]),
        (
            Filter::TitleContains { text: "CO".into() },
            vec!["Big conference", "Coffee"],
        ),
        (
            Filter::Contains {
                field: field("place"),
                text: "LIBR".into(),
            },
            vec!["Autumn meetup"],
        ),
        (
            Filter::Contains {
                field: field("place"),
                text: "%".into(),
            },
            vec![],
        ),
        (
            Filter::Equals {
                field: field("place"),
                value: text("Online"),
            },
            vec!["Autumn meetup"],
        ),
        (
            Filter::Equals {
                field: field("place"),
                value: text("Onl"),
            },
            vec![],
        ),
        (
            Filter::Equals {
                field: field("free"),
                value: FieldValue::Bool(true),
            },
            vec!["Big conference"],
        ),
        (
            Filter::AtLeast {
                field: field("seats"),
                value: Bound::Int(10),
            },
            vec!["Big conference"],
        ),
        (
            Filter::AtMost {
                field: field("seats"),
                value: Bound::Int(10),
            },
            vec!["Autumn meetup"],
        ),
    ] {
        assert_eq!(
            site.titles(&view(vec![filter.clone()])).await,
            expected,
            "{filter:?}"
        );
    }
    let both = vec![
        Filter::TitleContains { text: "co".into() },
        Filter::AtLeast {
            field: field("seats"),
            value: Bound::Int(10),
        },
    ];
    assert_eq!(site.titles(&view(both)).await, ["Big conference"]);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn values_cannot_change_the_query(db: PgPool) {
    let site = Site::new(&db).await;
    site.add("Event", &[]).await;
    let attack = "x' OR '1'='1'; DROP TABLE entity; --";
    let mut view = view(vec![
        Filter::Contains {
            field: attack.into(),
            text: attack.into(),
        },
        Filter::AtLeast {
            field: attack.into(),
            value: Bound::Int(0),
        },
    ]);
    view.sort.by = SortBy::Field(attack.into());
    assert!(site.titles(&view).await.is_empty());
    view.filters.clear();
    assert_eq!(site.titles(&view).await, ["Event"]);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn numbers_sort_as_numbers_and_missing_values_come_last(db: PgPool) {
    let site = Site::new(&db).await;
    for (title, seats) in [("Hundred", Some(100)), ("None", None), ("Nine", Some(9))] {
        let seats: Vec<_> = seats
            .map(|seats| ("seats", FieldValue::Int(seats)))
            .into_iter()
            .collect();
        site.add(title, &seats).await;
    }
    let mut view = view(vec![]);
    view.sort.by = SortBy::Field("seats".into());
    assert_eq!(site.titles(&view).await, ["Nine", "Hundred", "None"]);
    view.sort.descending = true;
    assert_eq!(site.titles(&view).await, ["Hundred", "Nine", "None"]);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn pages_count_only_published_content(db: PgPool) {
    let site = Site::new(&db).await;
    for title in ["a", "b", "c"] {
        site.add(title, &[]).await;
    }
    let mut draft = Node::new("event", None);
    draft.title = "draft".into();
    site.content.save(draft, None).await.unwrap();

    let mut view = view(vec![]);
    view.page_size = 2;
    let last = site.views.run(&view, 2).await.unwrap();
    assert_eq!((last.total, last.pages, last.nodes.len()), (3, 2, 1));
    for missing in [0, 3] {
        assert!(matches!(
            site.views.run(&view, missing).await,
            Err(Error::NotFound)
        ));
    }
    view.filters.push(Filter::TitleContains {
        text: "nothing".into(),
    });
    assert_eq!(site.views.run(&view, 1).await.unwrap().pages, 1);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn views_are_stored_at_a_path_of_their_own(db: PgPool) {
    let site = Site::new(&db).await;
    let none = PermissionRegistry::default();
    let original = view(vec![]);
    site.views.save(None, &original, &none).await.unwrap();
    assert_eq!(site.views.at_path("/events").await.unwrap(), original);

    // Content cannot take the path, and views cannot take content's.
    let mut node = Node::new("event", None);
    node.title = "Event".into();
    node.alias = Some("/events".into());
    assert!(matches!(
        site.content.save(node.clone(), None).await,
        Err(Error::Invalid(_))
    ));
    node.alias = Some("/taken".into());
    site.content.save(node, None).await.unwrap();
    let mut changed = original.clone();
    changed.path = "/taken".into();
    let result = site.views.save(Some(&original), &changed, &none).await;
    assert!(matches!(result, Err(Error::Invalid(errors)) if errors.contains_key("path")));

    changed.path = "/calendar".into();
    site.views
        .save(Some(&original), &changed, &none)
        .await
        .unwrap();
    assert!(matches!(
        site.views.at_path("/events").await,
        Err(Error::NotFound)
    ));
    let outdated = site.views.save(Some(&original), &original, &none).await;
    assert!(matches!(outdated, Err(Error::Conflict)));
    site.views.delete("events").await.unwrap();
    assert!(matches!(
        site.views.at_path("/calendar").await,
        Err(Error::NotFound)
    ));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn mistakes_are_reported_by_field(db: PgPool) {
    let site = Site::new(&db).await;
    let mut wrong = view(vec![
        Filter::AtLeast {
            field: "place".into(),
            value: Bound::Int(1),
        },
        Filter::Equals {
            field: "seats".into(),
            value: text("five"),
        },
        Filter::Tagged {
            term: EntityId(999),
        },
        Filter::TitleContains { text: " ".into() },
        Filter::Contains {
            field: "missing".into(),
            text: "x".into(),
        },
    ]);
    wrong.path = "/admin".into();
    wrong.permission = Some("typo".into());
    wrong.sort.by = SortBy::Field("tags".into());
    wrong.page_size = 0;
    let result = site
        .views
        .save(None, &wrong, &PermissionRegistry::default())
        .await;
    let Err(Error::Invalid(errors)) = result else {
        panic!()
    };
    let fields: Vec<_> = errors.keys().map(String::as_str).collect();
    assert_eq!(
        fields,
        [
            "filters.0",
            "filters.1",
            "filters.2",
            "filters.3",
            "filters.4",
            "page_size",
            "path",
            "permission",
            "sort"
        ]
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn terms_follow_changes_to_content_and_its_type(db: PgPool) {
    let site = Site::new(&db).await;
    let id = site.content.add_term(&tags(), "Rust").await.unwrap();
    let of_term = View::of_term(&site.content.term(id).await.unwrap());
    let node = site.add("First", &[("tags", FieldValue::Ref(id))]).await;
    assert_eq!(site.titles(&of_term).await, ["First"]);

    let mut without_tags = event();
    without_tags.fields.pop();
    site.content
        .update_type(&event(), &without_tags)
        .await
        .unwrap();
    assert!(site.titles(&of_term).await.is_empty());
    site.content
        .update_type(&without_tags, &event())
        .await
        .unwrap();
    assert_eq!(site.titles(&of_term).await, ["First"]);

    let mut node = site.content.load(node).await.unwrap().unwrap();
    node.fields.remove("tags");
    site.content.save(node, None).await.unwrap();
    assert!(site.titles(&of_term).await.is_empty());
}
