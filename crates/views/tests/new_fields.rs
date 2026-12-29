#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use rustpal_core::FieldValue;
use rustpal_entity::{Content, ContentType, FieldDefinition, ListOption, Node, State};
use rustpal_views::{Bound, Filter, Known, Sort, SortBy, View, Views};
use sqlx::PgPool;

fn gig() -> ContentType {
    let field = |name: &str, field_type: &str| FieldDefinition {
        name: name.into(),
        label: name.into(),
        field_type: field_type.into(),
        required: false,
        multiple: false,
        ..Default::default()
    };
    let mut kind = field("kind", "list");
    kind.options = ["rock", "jazz"]
        .map(|key| ListOption {
            key: key.into(),
            label: key.into(),
        })
        .to_vec();
    ContentType {
        preview_url: None,
        workflow: None,
        id: "gig".into(),
        label: "Gig".into(),
        fields: vec![
            field("day", "date"),
            field("doors", "date_time"),
            field("price", "decimal"),
            field("contact", "email"),
            kind,
        ],
        ..Default::default()
    }
}

struct Site {
    content: Arc<Content>,
    views: Views,
}

async fn site(db: &PgPool) -> Site {
    let content = Arc::new(Content::new(db.clone()).unwrap());
    content.create_type(&gig()).await.unwrap();
    let views = Views::new(db.clone(), content.clone());
    let gigs = [
        ("Early", "2026-03-01", "2026-03-01T18:00:00Z", 9.5, "rock"),
        ("Middle", "2026-06-15", "2026-06-15T20:00:00Z", 20.0, "jazz"),
        ("Late", "2026-12-24", "2026-12-24T19:30:00Z", 35.25, "rock"),
    ];
    for (title, day, doors, price, kind) in gigs {
        let mut node = Node::new("gig", None);
        node.title = title.into();
        node.state = State::published();
        for (name, value) in [
            ("day", FieldValue::Date(day.into())),
            ("doors", FieldValue::DateTime(doors.into())),
            ("price", FieldValue::Float(price)),
            ("contact", FieldValue::Text(format!("{title}@example.com"))),
            ("kind", FieldValue::Text(kind.into())),
        ] {
            node.fields.insert(name.into(), vec![value]);
        }
        content.save(node, None).await.unwrap();
    }
    Site { content, views }
}

fn view(filters: Vec<Filter>, by: SortBy, descending: bool) -> View {
    View {
        id: "gigs".into(),
        label: "Gigs".into(),
        path: "/gigs".into(),
        permission: None,
        content_type: Some("gig".into()),
        filters,
        sort: Sort { by, descending },
        page_size: 10,
        display: Default::default(),
        group_by: None,
        exposed: vec![],
    }
}

async fn titles(site: &Site, view: &View) -> Vec<String> {
    let results = site.views.run(view, 1).await.unwrap();
    results.nodes.into_iter().map(|node| node.title).collect()
}

fn text(text: &str) -> Bound {
    Bound::Text(text.into())
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_date_range_and_a_list_value_filter_the_list(db: PgPool) {
    let site = site(&db).await;
    let range = view(
        vec![
            Filter::AtLeast {
                field: "day".into(),
                value: text("2026-03-02"),
            },
            Filter::AtMost {
                field: "day".into(),
                value: text("2026-12-24"),
            },
        ],
        SortBy::Title,
        false,
    );
    assert_eq!(titles(&site, &range).await, ["Late", "Middle"]);

    let jazz = view(
        vec![Filter::Equals {
            field: "kind".into(),
            value: FieldValue::Text("jazz".into()),
        }],
        SortBy::Title,
        false,
    );
    assert_eq!(titles(&site, &jazz).await, ["Middle"]);

    let email = view(
        vec![Filter::Equals {
            field: "contact".into(),
            value: FieldValue::Text("Late@example.com".into()),
        }],
        SortBy::Title,
        false,
    );
    assert_eq!(titles(&site, &email).await, ["Late"]);

    let on_the_day = view(
        vec![Filter::Equals {
            field: "day".into(),
            value: FieldValue::Date("2026-06-15".into()),
        }],
        SortBy::Title,
        false,
    );
    assert_eq!(titles(&site, &on_the_day).await, ["Middle"]);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn decimals_and_times_are_compared_and_sorted(db: PgPool) {
    let site = site(&db).await;
    let from_ten = view(
        vec![
            Filter::AtLeast {
                field: "price".into(),
                value: Bound::Int(10),
            },
            Filter::AtMost {
                field: "price".into(),
                value: Bound::Float(35.0),
            },
        ],
        SortBy::Title,
        false,
    );
    assert_eq!(titles(&site, &from_ten).await, ["Middle"]);

    let after = view(
        vec![Filter::AtLeast {
            field: "doors".into(),
            value: text("2026-06-15T20:00:00Z"),
        }],
        SortBy::Field("doors".into()),
        true,
    );
    assert_eq!(titles(&site, &after).await, ["Late", "Middle"]);

    for (field, expected) in [
        ("day", ["Early", "Middle", "Late"]),
        ("price", ["Early", "Middle", "Late"]),
        // Ties go to the newest.
        ("kind", ["Middle", "Late", "Early"]),
    ] {
        let sorted = view(vec![], SortBy::Field(field.into()), false);
        assert_eq!(titles(&site, &sorted).await, expected, "{field}");
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn limits_have_to_suit_the_field(db: PgPool) {
    let site = site(&db).await;
    let types = [gig()];
    let known = Known {
        field_types: &site.content.field_types,
        types: &types,
        terms: &[],
        reserved_paths: &rustpal_core::ReservedPaths::default(),
    };
    let bad = |field: &str, value: Bound| {
        let at_least = Filter::AtLeast {
            field: field.into(),
            value,
        };
        let errors = view(vec![at_least], SortBy::Title, false).query_errors(&known);
        errors.contains_key("filters.0")
    };
    assert!(bad("day", text("2026-02-30")));
    assert!(bad("day", Bound::Int(5)));
    assert!(bad("doors", text("2026-06-15")));
    assert!(bad("price", text("5")));
    assert!(bad("contact", Bound::Int(5)));
    assert!(!bad("day", text("2026-02-28")));
    assert!(!bad("doors", text("2026-06-15T20:00:00Z")));
    assert!(!bad("price", Bound::Float(1.5)));
    assert!(!bad("price", Bound::Int(1)));
}

#[test]
fn saved_views_with_whole_number_limits_still_load() {
    let saved = r#"{"id":"v","label":"V","path":"/v","permission":null,"content_type":null,
        "filters":[{"test":"at_least","field":"seats","value":5},
                   {"test":"at_most","field":"price","value":2.5},
                   {"test":"at_least","field":"day","value":"2026-01-01"}],
        "sort":{"by":"created","descending":true},"page_size":10}"#;
    let view: View = serde_json::from_str(saved).unwrap();
    assert_eq!(
        view.filters[0],
        Filter::AtLeast {
            field: "seats".into(),
            value: Bound::Int(5)
        }
    );
    assert_eq!(
        view.filters[1],
        Filter::AtMost {
            field: "price".into(),
            value: Bound::Float(2.5)
        }
    );
    // Written again, whole numbers stay whole numbers.
    let json = serde_json::to_value(&view).unwrap();
    assert_eq!(json["filters"][0]["value"], 5);
}
