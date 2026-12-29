//! A small identity provider for tests: discovery, keys and a token endpoint,
//! with ID tokens signed by a fixed test key.

#![allow(dead_code, clippy::unwrap_used)]

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use axum::{
    Form, Json, Router,
    extract::State,
    routing::{get, post},
};
use openidconnect::{
    JsonWebKeyId, PkceCodeChallenge, PkceCodeVerifier, PrivateSigningKey,
    core::{
        CoreIdToken, CoreIdTokenClaims, CoreJsonWebKeySet, CoreJwsSigningAlgorithm,
        CoreRsaPrivateSigningKey,
    },
};
use serde_json::{Value, json};

pub const CLIENT_ID: &str = "rustpal-test";
pub const CLIENT_SECRET: &str = "client-secret-for-tests";
const PEM: &str = include_str!("test_rsa.pem");

/// Who the provider says the person is.
#[derive(Clone)]
pub struct Identity {
    pub subject: &'static str,
    pub email: Option<&'static str>,
    pub email_verified: bool,
    pub name: Option<&'static str>,
}

/// Ways to make the provider misbehave.
#[derive(Clone, Default)]
pub struct Tricks {
    pub nonce: Option<String>,
    pub audience: Option<String>,
}

struct Issued {
    identity: Identity,
    nonce: String,
    challenge: String,
    tricks: Tricks,
}

#[derive(Default)]
struct Inner {
    token_endpoint: Option<String>,
    codes: HashMap<String, Issued>,
    next: u32,
}

#[derive(Clone)]
pub struct Mock {
    pub issuer: String,
    inner: Arc<Mutex<Inner>>,
}

fn key() -> CoreRsaPrivateSigningKey {
    CoreRsaPrivateSigningKey::from_pem(PEM, Some(JsonWebKeyId::new("test".to_owned()))).unwrap()
}

impl Mock {
    pub async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let issuer = format!("http://{}", listener.local_addr().unwrap());
        let mock = Self {
            issuer,
            inner: Arc::default(),
        };
        let app = Router::new()
            .route("/.well-known/openid-configuration", get(discovery))
            .route("/jwks", get(jwks))
            .route("/token", post(token))
            .with_state(mock.clone());
        tokio::spawn(async move { axum::serve(listener, app).await });
        mock
    }

    /// Makes discovery name another token address.
    pub fn set_token_endpoint(&self, url: &str) {
        self.inner.lock().unwrap().token_endpoint = Some(url.to_owned());
    }

    /// What the provider does after the person signed in there: it sends them
    /// back with a code. Returns the code, and the state from `start_url`.
    pub fn sign_in(&self, start_url: &str, identity: Identity, tricks: Tricks) -> (String, String) {
        let url = url::Url::parse(start_url).unwrap();
        let query: HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(query["client_id"], CLIENT_ID);
        assert_eq!(query["response_type"], "code");
        assert_eq!(query["code_challenge_method"], "S256");
        assert!(query["scope"].contains("openid"));
        let mut inner = self.inner.lock().unwrap();
        inner.next += 1;
        let code = format!("code-{}", inner.next);
        inner.codes.insert(
            code.clone(),
            Issued {
                identity,
                nonce: query["nonce"].clone(),
                challenge: query["code_challenge"].clone(),
                tricks,
            },
        );
        (code, query["state"].clone())
    }
}

async fn discovery(State(mock): State<Mock>) -> Json<Value> {
    Json(json!({
        "issuer": mock.issuer,
        "authorization_endpoint": format!("{}/authorize", mock.issuer),
        "token_endpoint": mock
            .inner
            .lock()
            .unwrap()
            .token_endpoint
            .clone()
            .unwrap_or_else(|| format!("{}/token", mock.issuer)),
        "jwks_uri": format!("{}/jwks", mock.issuer),
        "response_types_supported": ["code"],
        "subject_types_supported": ["public"],
        "id_token_signing_alg_values_supported": ["RS256"],
    }))
}

async fn jwks() -> Json<CoreJsonWebKeySet> {
    Json(CoreJsonWebKeySet::new(vec![key().as_verification_key()]))
}

async fn token(
    State(mock): State<Mock>,
    Form(form): Form<HashMap<String, String>>,
) -> Result<Json<Value>, (axum::http::StatusCode, String)> {
    let bad = |text: &str| (axum::http::StatusCode::BAD_REQUEST, text.to_owned());
    let issued = mock
        .inner
        .lock()
        .unwrap()
        .codes
        .remove(form.get("code").map_or("", String::as_str))
        .ok_or_else(|| bad("unknown code"))?;
    let verifier = PkceCodeVerifier::new(form.get("code_verifier").cloned().unwrap_or_default());
    if PkceCodeChallenge::from_code_verifier_sha256(&verifier).as_str() != issued.challenge {
        return Err(bad("pkce failed"));
    }
    let identity = &issued.identity;
    let mut claims = json!({
        "iss": mock.issuer,
        "aud": [issued.tricks.audience.unwrap_or_else(|| CLIENT_ID.to_owned())],
        "exp": 4_000_000_000_u64,
        "iat": 1_700_000_000_u64,
        "sub": identity.subject,
        "nonce": issued.tricks.nonce.unwrap_or(issued.nonce),
    });
    if let Some(email) = identity.email {
        claims["email"] = json!(email);
        claims["email_verified"] = json!(identity.email_verified);
    }
    if let Some(name) = identity.name {
        claims["preferred_username"] = json!(name);
    }
    let claims: CoreIdTokenClaims = serde_json::from_value(claims).unwrap();
    let id_token = CoreIdToken::new(
        claims,
        &key(),
        CoreJwsSigningAlgorithm::RsaSsaPkcs1V15Sha256,
        None,
        None,
    )
    .unwrap();
    Ok(Json(json!({
        "access_token": "access",
        "token_type": "Bearer",
        "expires_in": 3600,
        "id_token": serde_json::to_value(id_token).unwrap(),
    })))
}
