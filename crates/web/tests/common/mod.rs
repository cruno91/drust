//! A browser-like client for the tests of logging in.

#![allow(dead_code, clippy::unwrap_used)]

use std::{net::SocketAddr, path::Path, sync::Arc};

use axum::{
    Router,
    body::{Body, to_bytes},
    extract::connect_info::MockConnectInfo,
    http::{Method, Request, StatusCode, header},
};
use object_store::memory::InMemory;
use rustpal_core::SecretKey;
use rustpal_web::{App, Assets, setup};
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

pub const PASSWORD: &str = "correct horse";
pub const KEY: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=";

pub struct Reply {
    pub status: StatusCode,
    pub location: Option<String>,
    pub cookies: Vec<String>,
    pub cache_control: Option<String>,
    pub body: String,
}

impl Reply {
    pub fn props(&self) -> Value {
        serde_json::from_str::<Value>(&self.body).unwrap()["props"].take()
    }

    /// The `name=value` part of a cookie that was set.
    pub fn cookie(&self, name: &str) -> Option<String> {
        self.cookies
            .iter()
            .find(|cookie| cookie.starts_with(&format!("{name}=")))
            .map(|cookie| cookie.split(';').next().unwrap().to_owned())
    }
}

#[derive(Clone)]
pub struct Client {
    pub router: Router,
    pub cookies: Vec<String>,
}

impl Client {
    /// A site with an administrator and no secret key, made once per test: later
    /// calls find the administrator there already.
    pub async fn site_for_setup(db: &PgPool) -> Self {
        let _ = setup(db, "admin", PASSWORD).await;
        Self::build(db, false)
    }

    pub async fn site(db: &PgPool, key: bool) -> Self {
        let _ = setup(db, "admin", PASSWORD).await;
        Self::build(db, key)
    }

    pub fn build(db: &PgPool, key: bool) -> Self {
        let mut app = App::new(
            db.clone(),
            Arc::new(InMemory::new()),
            Assets::default(),
            true,
        )
        .unwrap();
        if key {
            app = app.with_secret_key(SecretKey::parse(KEY).unwrap());
        }
        let peer = SocketAddr::from(([192, 0, 2, 1], 1000));
        let router = app
            .router(Path::new("none"))
            .unwrap()
            .layer(MockConnectInfo(peer));
        Self {
            router,
            cookies: vec![],
        }
    }

    /// The same browser with one more cookie.
    pub fn with_extra_cookie(&self, cookie: &str) -> Self {
        let mut cookies = self.cookies.clone();
        cookies.push(cookie.to_owned());
        Self {
            router: self.router.clone(),
            cookies,
        }
    }

    pub fn with_cookie(&self, cookie: &str) -> Self {
        Self {
            router: self.router.clone(),
            cookies: vec![cookie.to_owned()],
        }
    }

    pub async fn send(&self, method: Method, url: &str, body: Option<Value>) -> Reply {
        let mut request = Request::builder()
            .method(method)
            .uri(url)
            .header("x-inertia", "true")
            .header("x-inertia-version", "")
            .header(header::CONTENT_TYPE, "application/json");
        if !self.cookies.is_empty() {
            request = request.header(header::COOKIE, self.cookies.join("; "));
        }
        let body = body.map_or_else(Body::empty, |body| Body::from(body.to_string()));
        let response = self
            .router
            .clone()
            .oneshot(request.body(body).unwrap())
            .await
            .unwrap();
        let status = response.status();
        let location = response
            .headers()
            .get(header::LOCATION)
            .map(|value| value.to_str().unwrap().to_owned());
        let cache_control = response
            .headers()
            .get(header::CACHE_CONTROL)
            .map(|value| value.to_str().unwrap().to_owned());
        let cookies = response
            .headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .map(|value| value.to_str().unwrap().to_owned())
            .collect();
        let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        Reply {
            status,
            location,
            cookies,
            cache_control,
            body: String::from_utf8_lossy(&bytes).into_owned(),
        }
    }

    pub async fn get(&self, url: &str) -> Reply {
        self.send(Method::GET, url, None).await
    }

    pub async fn post(&self, url: &str, body: Value) -> Reply {
        self.send(Method::POST, url, Some(body)).await
    }

    /// A client that has logged in, for people without two-factor login.
    pub async fn log_in(&self, name: &str) -> Self {
        let reply = self
            .post("/user/login", json!({ "name": name, "password": PASSWORD }))
            .await;
        assert_eq!(reply.status, StatusCode::SEE_OTHER);
        self.with_cookie(&reply.cookie("session").unwrap())
    }
}
