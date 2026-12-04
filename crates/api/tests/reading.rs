#![allow(clippy::unwrap_used)]

use std::{net::IpAddr, sync::Arc};

use axum::{
    Extension, Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use object_store::memory::InMemory;
use rustpal_api::{Api, ClientAddress};
use rustpal_auth::{PermissionRegistry, RoleId, Roles};
use rustpal_core::FieldValue;
use rustpal_entity::{
    ACCESS_CONTENT, Content, ContentType, FieldDefinition, Node, State, Vocabulary, permissions,
};
use rustpal_media::{MediaLibrary, Upload};
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

struct Site {
    db: PgPool,
    content: Arc<Content>,
    media: MediaLibrary,
    router: Router,
}

impl Site {
    async fn new(db: PgPool) -> Self {
        let content = Arc::new(Content::new(db.clone()).unwrap());
        let tags = Vocabulary {
            id: "tags".into(),
            label: "Tags".into(),
        };
        content.create_vocabulary(&tags).await.unwrap();
        let field = |name: &str, field_type: &str, multiple| FieldDefinition {
            name: name.into(),
            label: name.into(),
            field_type: field_type.into(),
            required: false,
            multiple,
            vocabulary: (field_type == "term").then(|| "tags".into()),
        };
        let article = ContentType {
            id: "article".into(),
            label: "Article".into(),
            moderated: false,
            fields: vec![
                field("body", "rich_text", false),
                field("seats", "integer", false),
                field("tags", "term", true),
                field("photo", "media", false),
            ],
        };
        content.create_type(&article).await.unwrap();
        let media = MediaLibrary::new(db.clone(), Arc::new(InMemory::new()));
        let address = ClientAddress(IpAddr::from([192, 0, 2, 1]));
        let api = Api::new(db.clone(), content.clone(), media.clone());
        let site = Self {
            router: api.router().layer(Extension(address)),
            db,
            content,
            media,
        };
        site.open(true).await;
        site
    }

    /// Lets everyone see published content, or nobody.
    async fn open(&self, open: bool) {
        let mut defined = PermissionRegistry::default();
        for permission in permissions(&[], &[]) {
            defined.register(permission).unwrap();
        }
        Roles::update(&self.db, |roles| {
            if open {
                roles.grant(&RoleId::anonymous(), &ACCESS_CONTENT, &defined)
            } else {
                roles.revoke(&RoleId::anonymous(), &ACCESS_CONTENT)
            }
        })
        .await
        .unwrap();
    }

    async fn add(&self, title: &str, state: State, fields: &[(&str, FieldValue)]) {
        let mut node = Node::new("article", None);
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

    async fn get(&self, url: &str) -> (StatusCode, Value) {
        let request = Request::get(url).body(Body::empty()).unwrap();
        let response = self.router.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice(&body).unwrap())
    }

    /// Checks that a response is what the OpenAPI document promises.
    async fn check(&self, path: &str, response: &Value) {
        let (_, document) = self.get("/openapi.json").await;
        let operation = &document["paths"][path]["get"]["responses"]["200"];
        let mut schema = operation["content"]["application/json"]["schema"].clone();
        assert!(schema.is_object(), "{path} is not in the document");
        schema["components"] = document["components"].clone();
        let validator = jsonschema::validator_for(&schema).unwrap();
        let errors: Vec<_> = validator
            .iter_errors(response)
            .map(|e| e.to_string())
            .collect();
        assert!(errors.is_empty(), "{path}: {errors:?}");
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn responses_keep_to_the_contract(db: PgPool) {
    let site = Site::new(db).await;
    let tags = site.content.vocabulary("tags").await.unwrap();
    let rust = site.content.add_term(&tags, "Rust").await.unwrap();
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(9, 9)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let file = Upload {
        file_name: "a.png".into(),
        bytes: png.into_inner(),
        alt: "Sea".into(),
    };
    let photo = site.media.upload(file, None).await.unwrap();
    let text = format!("<p>Hi</p><img data-media=\"{photo}\">");
    let fields = [
        ("body", FieldValue::Html(text.into())),
        ("seats", FieldValue::Int(5)),
        ("tags", FieldValue::Ref(rust)),
        ("photo", FieldValue::Ref(photo)),
    ];
    site.add("Full", State::Published, &fields).await;
    site.add("Empty", State::Published, &[]).await;

    let (_, list) = site.get("/content/article").await;
    site.check("/content/article", &list).await;
    assert_eq!(
        list["data"][0]["fields"],
        json!({ "body": null, "seats": null, "tags": [], "photo": null })
    );
    let full = &list["data"][1];
    let (_, one) = site
        .get(&format!(
            "/content/article/{}",
            full["id"].as_str().unwrap()
        ))
        .await;
    site.check("/content/article/{id}", &one).await;
    assert_eq!(one, *full);

    let (_, terms) = site.get("/terms/tags").await;
    site.check("/terms/tags", &terms).await;
    assert_eq!(full["fields"]["tags"], json!([terms["data"][0]["id"]]));
    let photo = full["fields"]["photo"].as_str().unwrap();
    let (_, media) = site.get(&format!("/media/{photo}")).await;
    site.check("/media/{id}", &media).await;
    let body = full["fields"]["body"].as_str().unwrap();
    assert!(
        body.contains(photo) && body.contains(media["url"].as_str().unwrap()),
        "{body}"
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn lists_are_read_in_parts(db: PgPool) {
    let site = Site::new(db).await;
    for title in ["a", "b", "c"] {
        site.add(title, State::Published, &[]).await;
    }
    let (_, first) = site.get("/content/article?limit=2").await;
    // Content that is added in the meantime does not move the rest.
    site.add("d", State::Published, &[]).await;
    let cursor = first["next_cursor"].as_str().unwrap();
    let (_, rest) = site
        .get(&format!("/content/article?limit=2&cursor={cursor}"))
        .await;
    assert_eq!(
        (&rest["data"][0]["title"], &rest["next_cursor"]),
        (&json!("a"), &Value::Null)
    );
    assert_eq!(
        site.get("/content/article?limit=x").await.0,
        StatusCode::BAD_REQUEST
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn only_what_is_public_can_be_read_without_a_token(db: PgPool) {
    let site = Site::new(db).await;
    site.add("Draft", State::Draft, &[]).await;
    let (_, drafts) = site.get("/content/article?state=draft").await;
    assert_eq!(drafts["data"], json!([]));
    let uuid: String =
        sqlx::query_scalar("SELECT uuid::text FROM entity WHERE entity_type = 'node'")
            .fetch_one(&site.db)
            .await
            .unwrap();
    for url in ["/media", &format!("/content/article/{uuid}")] {
        let (status, problem) = site.get(url).await;
        assert_eq!(
            (status, &problem["status"]),
            (StatusCode::UNAUTHORIZED, &json!(401)),
            "{url}"
        );
    }
    for url in [
        "/content/missing",
        "/content/article/1",
        "/missing",
        &format!("/content/page/{uuid}"),
    ] {
        assert_eq!(site.get(url).await.0, StatusCode::NOT_FOUND, "{url}");
    }

    site.open(false).await;
    for url in ["/content/article", "/terms/tags", "/openapi.json"] {
        assert_eq!(site.get(url).await.0, StatusCode::UNAUTHORIZED, "{url}");
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn too_many_requests_are_refused(db: PgPool) {
    let site = Site::new(db).await;
    for _ in 0..300 {
        assert_eq!(site.get("/missing").await.0, StatusCode::NOT_FOUND);
    }
    assert_eq!(site.get("/missing").await.0, StatusCode::TOO_MANY_REQUESTS);
}
