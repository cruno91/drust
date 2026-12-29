#![allow(clippy::unwrap_used)]

mod common;

use axum::http::{StatusCode, header};
use common::Site;
use rustpal_auth::PermissionRegistry;
use rustpal_core::{EntityId, FieldValue};
use rustpal_entity::{ContentType, FieldDefinition, Node, State};
use rustpal_layout::{Layout, LinkTarget, Menu, MenuLink};
use rustpal_views::{ExposedFilter, ExposedKind, Sort, SortBy, View, Views};
use serde_json::{Value, json};
use sqlx::PgPool;

const EDITOR: [&str; 2] = ["access content", "view any unpublished content"];

fn field(name: &str, field_type: &str, multiple: bool) -> FieldDefinition {
    FieldDefinition {
        name: name.into(),
        label: name.into(),
        field_type: field_type.into(),
        required: false,
        multiple,
        vocabulary: (field_type == "term").then(|| "tags".into()),
        options: vec![],
        content_types: vec![],
        image_style: None,
    }
}

/// A site with a content type of stories that refer to terms and each other.
async fn site(db: PgPool) -> Site {
    let site = Site::new(db).await;
    let story = ContentType {
        preview_url: None,
        id: "story".into(),
        label: "Story".into(),
        workflow: None,
        fields: vec![
            field("headline", "text", false),
            field("tags", "term", true),
            field("related", "content", true),
            field("cover", "media", false),
        ],
        ..Default::default()
    };
    site.content.create_type(&story).await.unwrap();
    let note = ContentType {
        preview_url: None,
        id: "note".into(),
        label: "Note".into(),
        workflow: None,
        fields: vec![field("related", "content", true)],
        ..Default::default()
    };
    site.content.create_type(&note).await.unwrap();
    site
}

async fn note(site: &Site, title: &str, related: &[EntityId]) -> EntityId {
    let mut node = Node::new("note", None);
    node.title = title.into();
    node.state = State::published();
    let values = related.iter().map(|id| FieldValue::Ref(*id)).collect();
    node.fields.insert("related".into(), values);
    site.content.save(node, None).await.unwrap()
}

async fn story(site: &Site, title: &str, state: State, fields: &[(&str, FieldValue)]) -> EntityId {
    let mut node = Node::new("story", None);
    node.title = title.into();
    node.state = state;
    for (name, value) in fields {
        node.fields
            .entry((*name).into())
            .or_default()
            .push(value.clone());
    }
    site.content.save(node, None).await.unwrap()
}

fn ids(items: &Value) -> Vec<String> {
    items
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].as_str().unwrap().to_owned())
        .collect()
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn include_sends_what_is_referred_to_once_each(db: PgPool) {
    let site = site(db).await;
    let tags = site.content.vocabulary("tags").await.unwrap();
    let rust = site.content.add_term(&tags, "Rust").await.unwrap();
    let cover = site.add_photo().await;
    let cover_id: i64 = sqlx::query_scalar("SELECT entity_id FROM media_file")
        .fetch_one(&site.db)
        .await
        .unwrap();
    let base = note(&site, "Base", &[]).await;
    let shared = [
        ("tags", FieldValue::Ref(rust)),
        ("related", FieldValue::Ref(base)),
        ("cover", FieldValue::Ref(EntityId(cover_id))),
    ];
    story(&site, "One", State::published(), &shared).await;
    story(&site, "Two", State::published(), &shared).await;

    let (status, list) = site.get("/content/story?include=tags,related,cover").await;
    assert_eq!(status, StatusCode::OK);
    site.check("/content/story", &list).await;
    let included = list["included"].as_array().unwrap();
    // The term, the related story and the file, once although two stories use each.
    assert_eq!(included.len(), 3, "{included:?}");
    let kinds: Vec<_> = included
        .iter()
        .map(|item| item["entity"].as_str().unwrap())
        .collect();
    for kind in ["content", "term", "media"] {
        assert!(kinds.contains(&kind), "{kinds:?}");
    }
    assert!(ids(&list["included"]).contains(&cover));
    let term = included
        .iter()
        .find(|item| item["entity"] == "term")
        .unwrap();
    assert_eq!(term["name"], "Rust");

    // Without `include` nothing is added.
    let (_, plain) = site.get("/content/story").await;
    assert!(plain.get("included").is_none());

    // One item can include too.
    let one = list["data"][0]["id"].as_str().unwrap();
    let (_, item) = site
        .get(&format!("/content/story/{one}?include=tags"))
        .await;
    site.check("/content/story/{id}", &item).await;
    assert_eq!(item["included"].as_array().unwrap().len(), 1);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn what_the_caller_may_not_see_stays_an_id_and_editors_see_it(db: PgPool) {
    let site = site(db).await;
    let secret = story(&site, "Secret", State::draft(), &[]).await;
    story(
        &site,
        "Public",
        State::published(),
        &[("related", FieldValue::Ref(secret))],
    )
    .await;
    let secret_uuid = site.uuid(secret).await;

    let (_, anonymous) = site.get("/content/story?include=related").await;
    assert_eq!(anonymous["included"], json!([]));
    // The field still holds the ID, as without `include`.
    assert_eq!(
        anonymous["data"][0]["fields"]["related"],
        json!([secret_uuid])
    );
    assert!(!anonymous.to_string().contains("Secret"));

    let editor = site.token("editor", &EDITOR, true).await;
    let reply = site
        .fetch("/content/story?include=related", Some(&editor), &[])
        .await;
    assert_eq!(ids(&reply.body["included"]), [secret_uuid]);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn references_to_deleted_content_are_left_out(db: PgPool) {
    let site = site(db).await;
    let gone = story(&site, "Gone", State::published(), &[]).await;
    story(
        &site,
        "Kept",
        State::published(),
        &[("related", FieldValue::Ref(gone))],
    )
    .await;
    let node = site.content.load(gone).await.unwrap().unwrap();
    site.content.delete(&node).await.unwrap();
    let (status, list) = site.get("/content/story?include=related").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list["included"], json!([]));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn include_follows_two_levels_and_no_more(db: PgPool) {
    let site = site(db).await;
    let c = note(&site, "C", &[]).await;
    let b = note(&site, "B", &[c]).await;
    story(
        &site,
        "A",
        State::published(),
        &[("related", FieldValue::Ref(b))],
    )
    .await;
    let (_, list) = site.get("/content/story?include=related").await;
    assert_eq!(list["included"].as_array().unwrap().len(), 1);
    let (_, list) = site.get("/content/story?include=related.related").await;
    site.check("/content/story", &list).await;
    let titles: Vec<_> = list["included"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles, ["B", "C"]);
    let (status, problem) = site
        .get("/content/story?include=related.related.related")
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(problem["detail"].as_str().unwrap().contains("include"));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn at_most_fifty_items_are_included(db: PgPool) {
    let site = site(db).await;
    let tags = site.content.vocabulary("tags").await.unwrap();
    let mut terms = vec![];
    for number in 0..60 {
        let term = site
            .content
            .add_term(&tags, &format!("Tag {number}"))
            .await
            .unwrap();
        terms.push(("tags", FieldValue::Ref(term)));
    }
    story(&site, "Many", State::published(), &terms).await;
    let (_, list) = site.get("/content/story?include=tags").await;
    assert_eq!(list["included"].as_array().unwrap().len(), 50);
    assert_eq!(
        list["data"][0]["fields"]["tags"].as_array().unwrap().len(),
        60
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn unknown_names_in_fields_and_include_are_refused_by_name(db: PgPool) {
    let site = site(db).await;
    for (url, name) in [
        ("/content/story?fields=nope", "fields"),
        ("/content/story?include=headline", "include"),
        ("/content/story?include=nope", "include"),
        (
            "/content/story/00000000-0000-4000-8000-000000000000?fields=nope",
            "fields",
        ),
    ] {
        let (status, problem) = site.get(url).await;
        let expected = if url.contains("0000-4000") {
            StatusCode::NOT_FOUND
        } else {
            StatusCode::BAD_REQUEST
        };
        assert_eq!(status, expected, "{url}");
        if status == StatusCode::BAD_REQUEST {
            assert!(
                problem["detail"]
                    .as_str()
                    .unwrap()
                    .contains(&format!("`{name}`")),
                "{url}"
            );
            assert_eq!(problem["errors"][0]["pointer"], format!("/query/{name}"));
        }
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn fields_trims_what_is_sent(db: PgPool) {
    let site = site(db).await;
    let fields = [("headline", FieldValue::Text("Hello".into()))];
    story(&site, "A", State::published(), &fields).await;
    let (_, list) = site.get("/content/story?fields=headline").await;
    site.check_partial("/content/story", &list).await;
    let item = list["data"][0].as_object().unwrap();
    let mut keys: Vec<_> = item.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["fields", "id", "type", "url"]);
    assert_eq!(list["data"][0]["fields"], json!({ "headline": "Hello" }));

    let (_, list) = site.get("/content/story?fields=title,updated_at").await;
    let mut keys: Vec<_> = list["data"][0]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(keys, ["fields", "id", "title", "type", "updated_at", "url"]);
    assert_eq!(list["data"][0]["fields"], json!({}));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_path_leads_to_content_or_a_view_and_everything_else_is_the_same_404(db: PgPool) {
    let site = site(db).await;
    let mut node = Node::new("story", None);
    node.title = "About".into();
    node.state = State::published();
    node.alias = Some("/about".into());
    let about = site.content.save(node, None).await.unwrap();
    let mut node = Node::new("story", None);
    node.title = "Hidden".into();
    node.alias = Some("/hidden".into());
    site.content.save(node, None).await.unwrap();

    let views = Views::new(site.db.clone(), site.content.clone());
    let view = View {
        id: "news".into(),
        label: "News".into(),
        path: "/news".into(),
        permission: None,
        content_type: Some("story".into()),
        filters: vec![],
        sort: Sort {
            by: SortBy::Created,
            descending: true,
        },
        page_size: 10,
        display: Default::default(),
        group_by: None,
        exposed: vec![],
    };
    views
        .save(None, &view, &PermissionRegistry::default())
        .await
        .unwrap();

    let (status, found) = site.get("/route?path=/about").await;
    assert_eq!(status, StatusCode::OK);
    site.check("/route", &found).await;
    assert_eq!(
        found,
        json!({ "kind": "content", "type": "story", "id": site.uuid(about).await, "url": "/about" })
    );
    let (_, by_id) = site.get(&format!("/route?path=/node/{about}")).await;
    assert_eq!(by_id["id"], found["id"]);
    let (_, trailing) = site.get("/route?path=/about/").await;
    assert_eq!(trailing["id"], found["id"]);
    let (_, view) = site.get("/route?path=/news").await;
    site.check("/route", &view).await;
    assert_eq!(
        view,
        json!({ "kind": "view", "id": "news", "url": "/news" })
    );

    let hidden = site.fetch("/route?path=/hidden", None, &[]).await;
    let unknown = site.fetch("/route?path=/nothing-here", None, &[]).await;
    assert_eq!(hidden.status, StatusCode::NOT_FOUND);
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
    assert_eq!(hidden.raw, unknown.raw);

    // An editor sees what is not published.
    let editor = site.token("editor", &EDITOR, true).await;
    let reply = site.fetch("/route?path=/hidden", Some(&editor), &[]).await;
    assert_eq!(reply.status, StatusCode::OK);

    for url in ["/route", "/route?path=about", "/route?path=//evil.example"] {
        assert_eq!(site.get(url).await.0, StatusCode::BAD_REQUEST, "{url}");
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn the_front_page_is_found_at_the_root(db: PgPool) {
    let site = site(db).await;
    let home = story(&site, "Home", State::published(), &[]).await;
    let layout = Layout::new(
        site.db.clone(),
        site.content.clone(),
        Views::new(site.db.clone(), site.content.clone()),
        site.media.clone(),
    )
    .unwrap();
    let before = layout.site().await.unwrap();
    let mut after = before.clone();
    after.front_page = Some(LinkTarget::Node(home));
    layout.save_site(&before, &after).await.unwrap();

    let (_, root) = site.get("/route?path=/").await;
    assert_eq!(root["id"], site.uuid(home).await);
    let (_, settings) = site.get("/site").await;
    site.check("/site", &settings).await;
    assert_eq!(settings["name"], "Rustpal");
    assert_eq!(settings["front_page"]["id"], root["id"]);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn menus_leave_out_links_to_content_that_is_not_published(db: PgPool) {
    let site = site(db).await;
    let open = story(&site, "Open", State::published(), &[]).await;
    let draft = story(&site, "Draft", State::draft(), &[]).await;
    let layout = Layout::new(
        site.db.clone(),
        site.content.clone(),
        Views::new(site.db.clone(), site.content.clone()),
        site.media.clone(),
    )
    .unwrap();
    let link = |label: &str, id| MenuLink {
        label: label.into(),
        target: LinkTarget::Node(id),
        children: vec![],
    };
    let menu = Menu {
        id: "footer".into(),
        label: "Footer".into(),
        links: vec![
            MenuLink {
                children: vec![link("Draft child", draft)],
                ..link("Open", open)
            },
            link("Draft", draft),
        ],
    };
    layout.save_menu(None, &menu).await.unwrap();

    let (status, shown) = site.get("/menus/footer").await;
    assert_eq!(status, StatusCode::OK);
    site.check("/menus/{id}", &shown).await;
    assert_eq!(shown["links"].as_array().unwrap().len(), 1);
    assert_eq!(shown["links"][0]["label"], "Open");
    assert_eq!(shown["links"][0]["children"], json!([]));
    assert!(!shown.to_string().contains("Draft"));

    let editor = site.token("editor", &EDITOR, true).await;
    let reply = site.fetch("/menus/footer", Some(&editor), &[]).await;
    assert_eq!(reply.body["links"].as_array().unwrap().len(), 2);
    assert_eq!(site.get("/menus/missing").await.0, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_view_is_read_as_content_in_pages(db: PgPool) {
    let site = site(db).await;
    for title in ["a", "b", "c"] {
        story(&site, title, State::published(), &[]).await;
    }
    story(&site, "draft", State::draft(), &[]).await;
    let views = Views::new(site.db.clone(), site.content.clone());
    let view = View {
        id: "all".into(),
        label: "All".into(),
        path: "/all".into(),
        permission: Some("administer views".into()),
        content_type: None,
        filters: vec![],
        sort: Sort {
            by: SortBy::Title,
            descending: false,
        },
        page_size: 2,
        display: Default::default(),
        group_by: None,
        exposed: vec![],
    };
    let mut registry = PermissionRegistry::default();
    for permission in rustpal_views::permissions() {
        registry.register(permission).unwrap();
    }
    views.save(None, &view, &registry).await.unwrap();

    // Its own permission applies.
    assert_eq!(site.get("/views/all").await.0, StatusCode::UNAUTHORIZED);
    let reader = site
        .token("reader", &["access content", "administer views"], true)
        .await;
    let reply = site.fetch("/views/all", Some(&reader), &[]).await;
    assert_eq!(reply.status, StatusCode::OK);
    site.check("/views/{id}", &reply.body).await;
    assert_eq!(
        (reply.body["total"].as_i64(), reply.body["pages"].as_i64()),
        (Some(3), Some(2))
    );
    let titles: Vec<_> = reply.body["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles, ["a", "b"]);
    let second = site.fetch("/views/all?page=2", Some(&reader), &[]).await;
    assert_eq!(second.body["data"][0]["title"], "c");
    assert_eq!(
        site.fetch("/views/all?page=9", Some(&reader), &[])
            .await
            .status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        site.fetch("/views/nope", Some(&reader), &[]).await.status,
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn anonymous_answers_can_be_cached_and_token_answers_cannot(db: PgPool) {
    let site = site(db).await;
    let id = story(&site, "A", State::published(), &[]).await;

    let first = site.fetch("/content/story", None, &[]).await;
    assert_eq!(first.status, StatusCode::OK);
    let etag = first.etag.clone().unwrap();
    assert_eq!(
        first.headers[header::CACHE_CONTROL],
        "public, max-age=0, s-maxage=60"
    );
    assert_eq!(first.headers[header::VARY], "Authorization");
    let tags = first.headers["cache-tag"].to_str().unwrap();
    assert!(
        tags.split(' ').any(|tag| tag == format!("node:{id}")),
        "{tags}"
    );

    let again = site
        .fetch("/content/story", None, &[("if-none-match", &etag)])
        .await;
    assert_eq!(again.status, StatusCode::NOT_MODIFIED);
    assert!(again.raw.is_empty());
    assert_eq!(again.etag.as_deref(), Some(etag.as_str()));
    let other = site
        .fetch("/content/story", None, &[("if-none-match", "\"nope\"")])
        .await;
    assert_eq!(other.status, StatusCode::OK);

    // A change gives a new ETag.
    story(&site, "B", State::published(), &[]).await;
    let changed = site.fetch("/content/story", None, &[]).await;
    assert_ne!(changed.etag.as_deref(), Some(etag.as_str()));

    let token = site.token("reader", &["access content"], true).await;
    let private = site
        .fetch("/content/story", Some(&token), &[("if-none-match", &etag)])
        .await;
    assert_eq!(private.status, StatusCode::OK);
    assert_eq!(private.headers[header::CACHE_CONTROL], "private, no-cache");
    assert!(private.headers.get("cache-tag").is_none());

    // Single items, menus and the rest too.
    let one = site.uuid(id).await;
    let item = site
        .fetch(&format!("/content/story/{one}"), None, &[])
        .await;
    assert!(item.etag.is_some());
    let missing = site
        .fetch(
            "/content/story/00000000-0000-4000-8000-000000000000",
            None,
            &[],
        )
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    assert!(missing.headers.get(header::CACHE_CONTROL).is_none());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn the_document_describes_the_new_parameters_and_paths(db: PgPool) {
    let site = site(db).await;
    let (_, document) = site.get("/openapi.json").await;
    for path in ["/route", "/menus/{id}", "/site", "/views/{id}"] {
        assert!(document["paths"][path]["get"].is_object(), "{path}");
    }
    let parameters = &document["components"]["parameters"];
    for name in ["fields", "include"] {
        assert!(parameters[name].is_object(), "{name}");
    }
    // Caching: the ETag, the conditional request and the answers it gives.
    let read = &document["paths"]["/content/story"]["get"];
    assert!(
        read["parameters"]
            .to_string()
            .contains("parameters/ifNoneMatch")
    );
    assert_eq!(parameters["ifNoneMatch"]["name"], "If-None-Match");
    assert!(read["responses"]["304"].is_object() && read["responses"]["413"].is_object());
    let sent = read["responses"]["200"]["headers"].to_string();
    for name in ["ETag", "Cache-Tag", "Cache-Control", "Vary"] {
        assert!(sent.contains(name), "{name}");
    }
    let list = &document["paths"]["/content/story"]["get"]["parameters"];
    let text = list.to_string();
    assert!(
        text.contains("parameters/fields") && text.contains("parameters/include"),
        "{text}"
    );
}

async fn draft_note(site: &Site, title: &str) -> EntityId {
    let mut node = Node::new("note", None);
    node.title = title.into();
    node.state = State::draft();
    site.content.save(node, None).await.unwrap()
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_node_with_many_references_does_not_load_them_all(db: PgPool) {
    let site = site(db).await;
    // 205 references that the caller may not see, and then one that it may.
    let mut related = vec![];
    for number in 0..205 {
        related.push(draft_note(&site, &format!("Draft {number}")).await);
    }
    related.push(note(&site, "Last", &[]).await);
    let fields: Vec<_> = related
        .iter()
        .map(|id| ("related", FieldValue::Ref(*id)))
        .collect();
    story(&site, "Many", State::published(), &fields).await;

    let (status, list) = site.get("/content/story?include=related").await;
    assert_eq!(status, StatusCode::OK);
    // Only a limited number of references is looked at, so the last one is
    // not reached. It stays an ID, as everything that is not included.
    assert_eq!(list["included"], json!([]));
    assert_eq!(
        list["data"][0]["fields"]["related"]
            .as_array()
            .unwrap()
            .len(),
        206
    );
    // The same references, for someone who sees them: no more than 50.
    let editor = site.token("editor", &EDITOR, true).await;
    let reply = site
        .fetch("/content/story?include=related", Some(&editor), &[])
        .await;
    assert_eq!(reply.body["included"].as_array().unwrap().len(), 50);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn the_second_level_only_follows_what_was_included(db: PgPool) {
    let site = site(db).await;
    let deep = note(&site, "Deep", &[]).await;
    let mut related = vec![];
    for number in 0..50 {
        related.push(note(&site, &format!("Near {number}"), &[]).await);
    }
    // The 51st is over the cap, so what it refers to is not followed either.
    related.push(note(&site, "Over", &[deep]).await);
    let fields: Vec<_> = related
        .iter()
        .map(|id| ("related", FieldValue::Ref(*id)))
        .collect();
    story(&site, "Many", State::published(), &fields).await;
    let (_, list) = site.get("/content/story?include=related.related").await;
    let included = list["included"].as_array().unwrap();
    assert_eq!(included.len(), 50);
    assert!(!list.to_string().contains("\"Deep\"") && !list.to_string().contains("\"Over\""));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_view_takes_the_filters_that_it_exposes_and_ignores_other_parameters(db: PgPool) {
    let site = site(db).await;
    for title in ["Apple pie", "Banana bread", "Apple tart"] {
        story(&site, title, State::published(), &[]).await;
    }
    let views = Views::new(site.db.clone(), site.content.clone());
    let view = View {
        id: "food".into(),
        label: "Food".into(),
        path: "/food".into(),
        permission: None,
        content_type: Some("story".into()),
        filters: vec![],
        sort: Sort {
            by: SortBy::Title,
            descending: false,
        },
        page_size: 10,
        display: Default::default(),
        group_by: None,
        exposed: vec![ExposedFilter {
            key: "words".into(),
            label: "Words".into(),
            kind: ExposedKind::Keywords,
        }],
    };
    views
        .save(None, &view, &PermissionRegistry::default())
        .await
        .unwrap();
    let (_, all) = site.get("/views/food").await;
    assert_eq!(all["total"], 3);
    let (status, apples) = site.get("/views/food?words=apple").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(apples["total"], 2);
    let (_, other) = site.get("/views/food?unknown=apple").await;
    assert_eq!(other["total"], 3);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn an_old_path_is_a_redirect_that_follows_who_may_see_the_target(db: PgPool) {
    let site = site(db).await;
    let mut node = Node::new("story", None);
    node.title = "About".into();
    node.state = State::published();
    node.alias = Some("/about".into());
    let about = site.content.save(node, None).await.unwrap();
    let mut moved = site.content.load(about).await.unwrap().unwrap();
    moved.alias = Some("/about-us".into());
    site.content.save(moved, None).await.unwrap();

    let (status, found) = site.get("/route?path=/about").await;
    assert_eq!(status, StatusCode::OK);
    site.check("/route", &found).await;
    assert_eq!(
        found,
        json!({ "kind": "redirect", "url": "/about-us", "status": 301 })
    );

    // A redirect that was made by hand may lead to another site.
    site.content
        .add_redirect("/partner", "https://partner.example/offer", 302, None, true)
        .await
        .unwrap();
    let (_, outside) = site.get("/route?path=/partner").await;
    site.check("/route", &outside).await;
    assert_eq!(
        outside,
        json!({ "kind": "redirect", "url": "https://partner.example/offer", "status": 302 })
    );

    // Content that visitors may not see is renamed: the old path says nothing.
    let mut node = Node::new("story", None);
    node.title = "Secret".into();
    node.alias = Some("/launch".into());
    let secret = site.content.save(node, None).await.unwrap();
    let mut moved = site.content.load(secret).await.unwrap().unwrap();
    moved.alias = Some("/secret-acquisition".into());
    site.content.save(moved, None).await.unwrap();
    let old = site.fetch("/route?path=/launch", None, &[]).await;
    let unknown = site.fetch("/route?path=/nothing-here", None, &[]).await;
    assert_eq!(old.status, StatusCode::NOT_FOUND);
    assert_eq!(old.raw, unknown.raw);
    let editor = site.token("editor", &EDITOR, true).await;
    let reply = site.fetch("/route?path=/launch", Some(&editor), &[]).await;
    assert_eq!(reply.status, StatusCode::OK);
    let text = String::from_utf8_lossy(&reply.raw);
    assert!(text.contains("/secret-acquisition"), "{text}");
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn content_carries_the_meta_tags_that_the_page_has(db: PgPool) {
    let site = site(db).await;
    let mut node = Node::new("story", None);
    node.title = "About".into();
    node.state = State::published();
    node.alias = Some("/about".into());
    node.fields.insert(
        "headline".into(),
        vec![FieldValue::Text("Who we are".into())],
    );
    let about = site.content.save(node, None).await.unwrap();
    let uuid = site.uuid(about).await;
    let (status, item) = site.get(&format!("/content/story/{uuid}")).await;
    assert_eq!(status, StatusCode::OK);
    site.check("/content/story/{id}", &item).await;
    let meta = &item["meta"];
    assert_eq!(meta["title"], "About");
    assert_eq!(meta["canonical"], "http://localhost/about");
    assert_eq!(meta["noindex"], false);
    assert_eq!(meta["image"], Value::Null);
}
