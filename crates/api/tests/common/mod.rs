#![allow(clippy::unwrap_used, dead_code)]

use std::{net::IpAddr, sync::Arc};

use axum::{
    Extension, Router,
    body::{Body, to_bytes},
    http::{Method, Request, StatusCode, header},
};
use object_store::memory::InMemory;
use rustpal_api::{Api, ClientAddress};
use rustpal_auth::{ApiToken, PermissionId, PermissionRegistry, Role, RoleId, Roles, User};
use rustpal_core::FieldValue;
use rustpal_entity::{
    ACCESS_CONTENT, Content, ContentType, FieldDefinition, Node, State, Vocabulary, permissions,
    workflow_permissions,
};
use rustpal_media::{MediaLibrary, Upload};
use serde_json::Value;
use sqlx::PgPool;
use tower::ServiceExt;

pub struct Site {
    pub db: PgPool,
    pub content: Arc<Content>,
    pub media: MediaLibrary,
    router: Router,
}

impl Site {
    pub async fn new(db: PgPool) -> Self {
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
            options: vec![],
            content_types: vec![],
            image_style: None,
        };
        let article = ContentType {
            id: "article".into(),
            label: "Article".into(),
            workflow: None,
            fields: vec![
                field("body", "rich_text", false),
                field("seats", "integer", false),
                field("tags", "term", true),
                field("photo", "media", false),
            ],
            ..Default::default()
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
    pub async fn open(&self, open: bool) {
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

    pub async fn add(&self, title: &str, state: State, fields: &[(&str, FieldValue)]) {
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

    pub async fn get(&self, url: &str) -> (StatusCode, Value) {
        let request = Request::get(url).body(Body::empty()).unwrap();
        let response = self.router.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice(&body).unwrap())
    }

    /// Checks that a response is what the OpenAPI document promises.
    pub async fn check(&self, path: &str, response: &Value) {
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

    /// Adds an image and returns its UUID.
    pub async fn add_photo(&self) -> String {
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbImage::new(9, 9)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let file = Upload {
            file_name: "a.png".into(),
            bytes: png.into_inner(),
            alt: "Sea".into(),
        };
        let id = self.media.upload(file, None).await.unwrap();
        sqlx::query_scalar("SELECT uuid::text FROM entity WHERE id = $1")
            .bind(id.0)
            .fetch_one(&self.db)
            .await
            .unwrap()
    }

    /// Creates a user with these permissions, and returns a token for them.
    pub async fn token(&self, name: &str, granted: &[&'static str], read_only: bool) -> String {
        let types = self.content.types().await.unwrap();
        let mut defined = PermissionRegistry::default();
        let workflows = self.content.workflows().await.unwrap();
        for permission in permissions(&types, &[])
            .into_iter()
            .chain(workflow_permissions(&workflows))
        {
            defined.register(permission).unwrap();
        }
        let role = RoleId::new(name).unwrap();
        Roles::update(&self.db, |roles| {
            roles.add(Role::new(role.clone(), name))?;
            granted
                .iter()
                .try_for_each(|id| roles.grant(&role, &PermissionId::new(id), &defined))
        })
        .await
        .unwrap();
        let user = User::create(&self.db, name, "correct horse", &[role])
            .await
            .unwrap();
        ApiToken::create(&self.db, user, "test", read_only, 30)
            .await
            .unwrap()
    }

    pub async fn send(
        &self,
        method: Method,
        url: &str,
        token: &str,
        etag: Option<&str>,
        body: &Value,
    ) -> Reply {
        let mut request = Request::builder()
            .method(method)
            .uri(url)
            .header(header::CONTENT_TYPE, "application/merge-patch+json")
            .header(header::AUTHORIZATION, format!("Bearer {token}"));
        if let Some(etag) = etag {
            request = request.header(header::IF_MATCH, etag);
        }
        let request = request.body(Body::from(body.to_string())).unwrap();
        let response = self.router.clone().oneshot(request).await.unwrap();
        let text = |name| {
            response
                .headers()
                .get(name)
                .map(|value| value.to_str().unwrap().to_owned())
        };
        Reply {
            status: response.status(),
            etag: text(header::ETAG),
            location: text(header::LOCATION),
            body: serde_json::from_slice(
                &to_bytes(response.into_body(), usize::MAX).await.unwrap(),
            )
            .unwrap_or_default(),
        }
    }
}

pub struct Reply {
    pub status: StatusCode,
    pub etag: Option<String>,
    pub location: Option<String>,
    pub body: Value,
}
