#![allow(clippy::unwrap_used)]

use std::{io::Cursor, sync::Arc};

use image::{ImageFormat, RgbImage};
use object_store::memory::InMemory;
use rustpal_auth::{
    Account, AccountPermissions, PermissionId, PermissionRegistry, Role, RoleId, Roles, UserId,
};
use rustpal_core::{EntityId, FieldValue};
use rustpal_entity::{
    Content, ContentType, Error, FieldDefinition, ListOption, Node, State, Vocabulary, permissions,
};
use rustpal_media::{MediaLibrary, Upload};
use rustpal_views::{Cell, Column, Display, Sort, SortBy, View, Viewer, Views};
use serde_json::json;
use sqlx::PgPool;

fn field(name: &str, field_type: &str) -> FieldDefinition {
    FieldDefinition {
        name: name.into(),
        label: name.into(),
        field_type: field_type.into(),
        ..FieldDefinition::default()
    }
}

fn event() -> ContentType {
    let tags = FieldDefinition {
        multiple: true,
        vocabulary: Some("tags".into()),
        ..field("tags", "term")
    };
    let venue = FieldDefinition {
        content_types: vec!["place".into()],
        ..field("venue", "content")
    };
    ContentType {
        preview_url: None,
        id: "event".into(),
        label: "Event".into(),
        workflow: None,
        fields: vec![
            tags,
            field("poster", "media"),
            field("day", "date"),
            venue,
            field("note", "text"),
            field("website", "link"),
            FieldDefinition {
                options: vec![ListOption {
                    key: "small".into(),
                    label: "Small one".into(),
                }],
                ..field("size", "list")
            },
        ],
        ..Default::default()
    }
}

fn place() -> ContentType {
    ContentType {
        preview_url: None,
        id: "place".into(),
        label: "Place".into(),
        workflow: None,
        fields: vec![field("city", "text"), field("capacity", "integer")],
        ..Default::default()
    }
}

struct Site {
    content: Arc<Content>,
    views: Views,
    media: MediaLibrary,
}

impl Site {
    async fn new(db: &PgPool) -> Self {
        let content = Arc::new(Content::new(db.clone()).unwrap());
        let tags = Vocabulary {
            id: "tags".into(),
            label: "Tags".into(),
        };
        content.create_vocabulary(&tags).await.unwrap();
        content.create_type(&place()).await.unwrap();
        content.create_type(&event()).await.unwrap();
        Self {
            views: Views::new(db.clone(), content.clone()),
            media: MediaLibrary::new(db.clone(), Arc::new(InMemory::new())),
            content,
        }
    }

    async fn add(
        &self,
        kind: &str,
        title: &str,
        state: State,
        fields: &[(&str, FieldValue)],
    ) -> i64 {
        let mut node = Node::new(kind, None);
        node.title = title.into();
        node.state = state;
        for (name, value) in fields {
            node.fields
                .entry((*name).into())
                .or_default()
                .push(value.clone());
        }
        self.content.save(node, None).await.unwrap().0
    }

    /// The rows that a visitor with the permissions sees.
    async fn rows(&self, view: &View, permissions: &AccountPermissions) -> Vec<Vec<Cell>> {
        let results = self.views.run(view, 1).await.unwrap();
        let viewer = Viewer {
            account: &Account::anonymous(),
            permissions,
        };
        let table = self
            .views
            .rows(view, &results.nodes, &viewer, &self.media)
            .await
            .unwrap();
        table.rows.into_iter().map(|row| row.cells).collect()
    }
}

fn visitor() -> AccountPermissions {
    let mut defined = PermissionRegistry::default();
    for permission in permissions(&[event()], &[]) {
        defined.register(permission).unwrap();
    }
    let mut roles = Roles::default();
    let id = RoleId::new("visitor").unwrap();
    roles.add(Role::new(id.clone(), "Visitor")).unwrap();
    roles
        .grant(&id, &PermissionId::new("access content"), &defined)
        .unwrap();
    roles.permissions_for(&Account::user(UserId(1), [id]))
}

fn text(text: &str) -> Cell {
    Cell::Text { text: text.into() }
}

fn view(display: Display) -> View {
    View {
        id: "events".into(),
        label: "Events".into(),
        path: "/events".into(),
        permission: None,
        content_type: Some("event".into()),
        filters: vec![],
        sort: Sort {
            by: SortBy::Title,
            descending: false,
        },
        page_size: 10,
        display,
        group_by: None,
        exposed: vec![],
    }
}

fn field_column(name: &str) -> Column {
    Column::Field { name: name.into() }
}

fn referenced(via: &str, field: &str) -> Column {
    Column::Referenced {
        via: via.into(),
        field: field.into(),
    }
}

fn photo() -> Upload {
    let mut bytes = Cursor::new(Vec::new());
    RgbImage::new(400, 300)
        .write_to(&mut bytes, ImageFormat::Png)
        .unwrap();
    Upload {
        file_name: "poster.png".into(),
        bytes: bytes.into_inner(),
        alt: "A poster".into(),
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_view_saved_before_displays_shows_teasers(db: PgPool) {
    let saved = json!({
        "id": "events", "label": "Events", "path": "/events", "permission": null,
        "content_type": "event", "filters": [],
        "sort": { "by": "title", "descending": false }, "page_size": 10,
    });
    let old: View = serde_json::from_value(saved).unwrap();
    assert_eq!(old.display, Display::Teasers);
    assert_eq!(old.group_by, None);

    let site = Site::new(&db).await;
    site.add("event", "Concert", State::published(), &[]).await;
    assert!(site.rows(&old, &visitor()).await.is_empty());
    assert_eq!(site.views.run(&old, 1).await.unwrap().nodes.len(), 1);
}

#[test]
fn displays_are_saved_with_their_columns() {
    let columns = vec![
        Column::Title,
        field_column("day"),
        referenced("venue", "city"),
    ];
    for display in [
        Display::Teasers,
        Display::List {
            columns: columns.clone(),
        },
        Display::Table { columns },
    ] {
        let view = View {
            group_by: (display != Display::Teasers).then_some(Column::Type),
            ..view(display)
        };
        let again: View = serde_json::from_str(&serde_json::to_string(&view).unwrap()).unwrap();
        assert_eq!(again, view);
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_table_shows_terms_media_dates_and_referenced_content(db: PgPool) {
    let site = Site::new(&db).await;
    let tags = site.content.vocabulary("tags").await.unwrap();
    let rust = site.content.add_term(&tags, "Rust").await.unwrap();
    let web = site.content.add_term(&tags, "Web").await.unwrap();
    let poster = site.media.upload(photo(), None).await.unwrap();
    let hall = site
        .add(
            "place",
            "Hall",
            State::published(),
            &[
                ("city", FieldValue::Text("Oslo".into())),
                ("capacity", FieldValue::Int(300)),
            ],
        )
        .await;
    site.add(
        "event",
        "Concert",
        State::published(),
        &[
            ("tags", FieldValue::Ref(rust)),
            ("tags", FieldValue::Ref(web)),
            ("poster", FieldValue::Ref(poster)),
            ("day", FieldValue::Date("2026-12-04".into())),
            ("venue", FieldValue::Ref(EntityId(hall))),
        ],
    )
    .await;
    site.add("event", "Quiet", State::published(), &[]).await;

    let columns = vec![
        Column::Title,
        Column::Type,
        field_column("tags"),
        field_column("poster"),
        field_column("day"),
        field_column("venue"),
        referenced("venue", "city"),
        referenced("venue", "capacity"),
        referenced("venue", "title"),
        field_column("note"),
        Column::Created,
    ];
    for display in [
        Display::Table {
            columns: columns.clone(),
        },
        Display::List {
            columns: columns.clone(),
        },
    ] {
        let rows = site.rows(&view(display), &visitor()).await;
        let [concert, quiet] = rows.as_slice() else {
            panic!("{rows:?}");
        };
        let link = |text: &str, url: String| Cell::Link {
            text: text.into(),
            url,
        };
        assert_eq!(concert[0], link("Concert", concert_url(&concert[0])));
        assert_eq!(concert[1], text("Event"));
        assert_eq!(
            concert[2],
            Cell::List {
                cells: vec![text("Rust"), text("Web")]
            }
        );
        let Cell::Image { src, alt } = &concert[3] else {
            panic!("{:?}", concert[3]);
        };
        // The thumbnail style that sites start with.
        assert!(src.starts_with("/files/styles/thumbnail/"), "{src}");
        assert_eq!(alt, "A poster");
        assert_eq!(
            concert[4],
            Cell::Date {
                value: "2026-12-04".into()
            }
        );
        assert_eq!(concert[5], link("Hall", format!("/node/{hall}")));
        assert_eq!(concert[6], text("Oslo"));
        assert_eq!(concert[7], text("300"));
        assert_eq!(concert[8], link("Hall", format!("/node/{hall}")));
        assert_eq!(concert[9], Cell::Empty);
        assert!(matches!(concert[10], Cell::DateTime { .. }));
        assert!(quiet[2..10].iter().all(|cell| *cell == Cell::Empty));
    }
}

fn concert_url(cell: &Cell) -> String {
    match cell {
        Cell::Link { url, .. } => url.clone(),
        other => panic!("{other:?}"),
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn unpublished_referenced_content_is_not_shown_to_visitors(db: PgPool) {
    let site = Site::new(&db).await;
    let secret = site
        .add(
            "place",
            "Secret",
            State::draft(),
            &[("city", FieldValue::Text("Bergen".into()))],
        )
        .await;
    site.add(
        "event",
        "Party",
        State::published(),
        &[("venue", FieldValue::Ref(EntityId(secret)))],
    )
    .await;
    let columns = vec![field_column("venue"), referenced("venue", "city")];
    let view = view(Display::Table { columns });

    let results = site.views.run(&view, 1).await.unwrap();
    let viewer = Viewer {
        account: &Account::anonymous(),
        permissions: &visitor(),
    };
    let table = site
        .views
        .rows(&view, &results.nodes, &viewer, &site.media)
        .await
        .unwrap();
    assert_eq!(table.rows[0].cells, [Cell::Empty, Cell::Empty]);
    // The page changes when the content is published.
    assert!(table.cache.tags.contains(&format!("node:{secret}")));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn results_are_grouped_by_the_value_next_to_each_other(db: PgPool) {
    let site = Site::new(&db).await;
    let note = |text: &str| [("note", FieldValue::Text(text.into()))];
    for (title, group) in [("A", "one"), ("B", "one"), ("C", "two")] {
        site.add("event", title, State::published(), &note(group))
            .await;
    }
    let view = View {
        group_by: Some(field_column("note")),
        ..view(Display::List {
            columns: vec![Column::Title],
        })
    };
    let results = site.views.run(&view, 1).await.unwrap();
    let viewer = Viewer {
        account: &Account::anonymous(),
        permissions: &visitor(),
    };
    let table = site
        .views
        .rows(&view, &results.nodes, &viewer, &site.media)
        .await
        .unwrap();
    let groups: Vec<_> = table.rows.iter().map(|row| row.group.clone()).collect();
    assert_eq!(
        groups,
        [Some(text("one")), Some(text("one")), Some(text("two"))]
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn columns_that_do_not_exist_are_refused_with_a_message(db: PgPool) {
    let site = Site::new(&db).await;
    let defined = &PermissionRegistry::default();
    let views = &site.views;
    let errors = |view: View| async move {
        match views.save(None, &view, defined).await {
            Err(Error::Invalid(errors)) => errors,
            other => panic!("{other:?}"),
        }
    };
    let table = |columns| view(Display::Table { columns });
    let found = errors(table(vec![
        Column::Title,
        field_column("nothing"),
        referenced("note", "city"),
        referenced("venue", "nothing"),
        referenced("venue", "city"),
    ]))
    .await;
    let keys: Vec<_> = found.keys().cloned().collect();
    assert_eq!(keys, ["columns.1", "columns.2", "columns.3"]);
    assert_eq!(found["columns.1"], "Choose a field of the content type.");

    let grouped = View {
        group_by: Some(field_column("nothing")),
        ..table(vec![Column::Title])
    };
    assert_eq!(
        errors(grouped).await["group_by"],
        "Choose a field of the content type."
    );
    let teasers = View {
        group_by: Some(Column::Type),
        ..view(Display::Teasers)
    };
    assert!(errors(teasers).await.contains_key("group_by"));

    // Without a content type there are no fields to choose.
    let any = View {
        content_type: None,
        ..table(vec![field_column("note")])
    };
    assert!(errors(any).await.contains_key("columns.0"));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn addresses_and_documents_are_not_pages_and_unsafe_values_are_dropped(db: PgPool) {
    let site = Site::new(&db).await;
    let notes = Upload {
        file_name: "notes.txt".into(),
        bytes: b"hello".to_vec(),
        alt: String::new(),
    };
    let notes = site.media.upload(notes, None).await.unwrap();
    let link = FieldValue::Link(rustpal_core::LinkValue {
        url: "https://example.com".into(),
        title: "Docs".into(),
    });
    site.add(
        "event",
        "Good",
        State::published(),
        &[
            ("website", link),
            ("poster", FieldValue::Ref(notes)),
            ("size", text_value("small")),
        ],
    )
    .await;
    let bad = site.add("event", "Old", State::published(), &[]).await;
    // Values that were stored before the checks existed.
    let stored = json!({
        "website": [{ "type": "link", "value": { "url": "javascript:alert(1)", "title": "Click" } }],
        "size": [{ "type": "text", "value": "huge" }],
    });
    sqlx::query(
        "UPDATE revision_translation SET fields = $1
        WHERE revision_id = (SELECT current_revision FROM entity WHERE id = $2)",
    )
    .bind(stored)
    .bind(bad)
    .execute(&db)
    .await
    .unwrap();

    let columns = vec![
        field_column("website"),
        field_column("poster"),
        field_column("size"),
    ];
    let rows = site
        .rows(&view(Display::Table { columns }), &visitor())
        .await;
    let [good, old] = rows.as_slice() else {
        panic!("{rows:?}");
    };
    // The titles sort the rows: Good, then Old.
    assert_eq!(
        good[0],
        Cell::Url {
            text: "Docs".into(),
            url: "https://example.com".into()
        }
    );
    assert!(
        matches!(&good[1], Cell::Url { text, url } if text == "notes" && url.starts_with("/files/"))
    );
    assert_eq!(good[2], text("Small one"));
    assert_eq!(old[0], text("Click"));
    assert_eq!(old[2], Cell::Empty);
}

fn text_value(value: &str) -> FieldValue {
    FieldValue::Text(value.into())
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_thumbnail_style_made_later_changes_the_cached_table(db: PgPool) {
    let site = Site::new(&db).await;
    let style = site.media.style("thumbnail").await.unwrap().unwrap();
    site.media.delete_style(&style).await.unwrap();
    let poster = site.media.upload(photo(), None).await.unwrap();
    site.add(
        "event",
        "Concert",
        State::published(),
        &[("poster", FieldValue::Ref(poster))],
    )
    .await;
    let view = view(Display::Table {
        columns: vec![field_column("poster")],
    });
    let results = site.views.run(&view, 1).await.unwrap();
    let viewer = Viewer {
        account: &Account::anonymous(),
        permissions: &visitor(),
    };
    let table = site
        .views
        .rows(&view, &results.nodes, &viewer, &site.media)
        .await
        .unwrap();
    assert!(matches!(&table.rows[0].cells[0], Cell::Image { src, .. } if !src.contains("styles")));
    assert!(table.cache.tags.contains("image_style:thumbnail"));
}

#[test]
fn a_referenced_column_is_named_after_the_types_the_reference_allows() {
    let labelled = |label: &str| ContentType {
        preview_url: None,
        id: label.to_lowercase(),
        label: label.into(),
        workflow: None,
        fields: vec![FieldDefinition {
            label: label.into(),
            ..field("when", "date")
        }],
        ..Default::default()
    };
    let venue = FieldDefinition {
        content_types: vec!["second".into()],
        ..field("venue", "content")
    };
    let own = ContentType {
        fields: vec![venue],
        ..event()
    };
    let types = [labelled("First"), labelled("Second"), own];
    let view = View {
        display: Display::Table {
            columns: vec![referenced("venue", "when")],
        },
        ..view(Display::Teasers)
    };
    assert_eq!(view.headings(&types), ["venue: Second"]);
}
