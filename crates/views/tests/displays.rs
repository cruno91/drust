#![allow(clippy::unwrap_used)]

use std::{io::Cursor, sync::Arc};

use image::{ImageFormat, RgbImage};
use object_store::memory::InMemory;
use rustpal_auth::{
    Account, AccountPermissions, PermissionId, PermissionRegistry, Role, RoleId, Roles, UserId,
};
use rustpal_core::{EntityId, FieldValue};
use rustpal_entity::{
    Content, ContentType, Error, FieldDefinition, Node, State, Vocabulary, permissions,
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
        id: "event".into(),
        label: "Event".into(),
        moderated: false,
        fields: vec![
            tags,
            field("poster", "media"),
            field("day", "date"),
            venue,
            field("note", "text"),
        ],
    }
}

fn place() -> ContentType {
    ContentType {
        id: "place".into(),
        label: "Place".into(),
        moderated: false,
        fields: vec![field("city", "text"), field("capacity", "integer")],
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
    site.add("event", "Concert", State::Published, &[]).await;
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
            State::Published,
            &[
                ("city", FieldValue::Text("Oslo".into())),
                ("capacity", FieldValue::Int(300)),
            ],
        )
        .await;
    site.add(
        "event",
        "Concert",
        State::Published,
        &[
            ("tags", FieldValue::Ref(rust)),
            ("tags", FieldValue::Ref(web)),
            ("poster", FieldValue::Ref(poster)),
            ("day", FieldValue::Date("2026-12-04".into())),
            ("venue", FieldValue::Ref(EntityId(hall))),
        ],
    )
    .await;
    site.add("event", "Quiet", State::Published, &[]).await;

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
            State::Draft,
            &[("city", FieldValue::Text("Bergen".into()))],
        )
        .await;
    site.add(
        "event",
        "Party",
        State::Published,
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
        site.add("event", title, State::Published, &note(group))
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
        [Some("one".into()), Some("one".into()), Some("two".into())]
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
