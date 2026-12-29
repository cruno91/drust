use std::collections::BTreeMap;

use axum::{
    Json,
    extract::rejection::{JsonRejection, QueryRejection},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use rustpal_auth::Error as AuthError;
use rustpal_entity::Error as EntityError;
use rustpal_media::Error as MediaError;
use serde::Serialize;

pub(crate) type Result<T, E = Problem> = std::result::Result<T, E>;

/// An error in the format of RFC 9457.
#[derive(Debug, Serialize)]
pub(crate) struct Problem {
    title: &'static str,
    #[serde(serialize_with = "as_number")]
    status: StatusCode,
    detail: String,
    /// What is wrong with the request, by part.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    errors: Vec<InvalidPart>,
}

#[derive(Debug, Serialize)]
struct InvalidPart {
    /// JSON Pointer to the part.
    pointer: String,
    detail: String,
}

fn as_number<S: serde::Serializer>(status: &StatusCode, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_u16(status.as_u16())
}

impl Problem {
    pub fn new(status: StatusCode, detail: impl Into<String>) -> Self {
        let title = status.canonical_reason().unwrap_or("Error");
        Self {
            title,
            status,
            detail: detail.into(),
            errors: vec![],
        }
    }

    /// A query parameter that cannot be used. The text names it.
    pub fn parameter(name: &str, detail: impl std::fmt::Display) -> Self {
        let mut problem = Self::new(
            StatusCode::BAD_REQUEST,
            format!("The parameter `{name}` cannot be used: {detail}"),
        );
        problem.errors = vec![InvalidPart {
            pointer: format!("/query/{name}"),
            detail: detail.to_string(),
        }];
        problem
    }

    pub fn not_found() -> Self {
        Self::new(StatusCode::NOT_FOUND, "This does not exist.")
    }

    pub fn too_many_requests() -> Self {
        Self::new(
            StatusCode::TOO_MANY_REQUESTS,
            "Too many requests. Try again in a minute.",
        )
    }

    /// Says what is wrong with each part of the content.
    pub fn invalid(errors: BTreeMap<String, String>) -> Self {
        let detail = "Some of the content is not valid.";
        let mut problem = Self::new(StatusCode::UNPROCESSABLE_ENTITY, detail);
        let errors = errors.into_iter().map(|(name, detail)| {
            let name = if name == "alias" {
                "path".to_owned()
            } else {
                name
            };
            InvalidPart {
                pointer: format!("/{}", name.replace('.', "/")),
                detail,
            }
        });
        problem.errors = errors.collect();
        problem
    }

    pub fn outdated() -> Self {
        let detail = "There is a newer version. Read it with ?version=latest and try again.";
        Self::new(StatusCode::PRECONDITION_FAILED, detail)
    }

    pub fn is_not_found(&self) -> bool {
        self.status == StatusCode::NOT_FOUND
    }

    fn internal(error: impl std::fmt::Debug) -> Self {
        // The details are for the log, not for clients.
        tracing::error!(?error, "API request failed");
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong.")
    }
}

impl IntoResponse for Problem {
    fn into_response(self) -> Response {
        let mut response = (self.status, Json(&self)).into_response();
        let headers = response.headers_mut();
        let mut set = |name, value| headers.insert(name, header::HeaderValue::from_static(value));
        set(header::CONTENT_TYPE, "application/problem+json");
        match self.status {
            StatusCode::UNAUTHORIZED => drop(set(header::WWW_AUTHENTICATE, "Bearer")),
            StatusCode::TOO_MANY_REQUESTS => drop(set(header::RETRY_AFTER, "60")),
            _ => {}
        }
        response
    }
}

impl From<sqlx::Error> for Problem {
    fn from(error: sqlx::Error) -> Self {
        Self::internal(error)
    }
}

impl From<AuthError> for Problem {
    fn from(error: AuthError) -> Self {
        Self::internal(error)
    }
}

impl From<EntityError> for Problem {
    fn from(error: EntityError) -> Self {
        match error {
            EntityError::NotFound | EntityError::UnknownType(_) => Self::not_found(),
            EntityError::Invalid(errors) => Self::invalid(errors),
            EntityError::Conflict => Self::outdated(),
            EntityError::Denied => Self::new(StatusCode::FORBIDDEN, error.to_string()),
            error => Self::internal(error),
        }
    }
}

impl From<MediaError> for Problem {
    fn from(error: MediaError) -> Self {
        match error {
            MediaError::Entity(error) => error.into(),
            error => Self::internal(error),
        }
    }
}

impl From<QueryRejection> for Problem {
    fn from(_: QueryRejection) -> Self {
        Self::new(
            StatusCode::BAD_REQUEST,
            "The address has a value that is not valid. Use whole numbers for the limit and the cursor.",
        )
    }
}

impl From<JsonRejection> for Problem {
    fn from(error: JsonRejection) -> Self {
        Self::new(error.status(), error.body_text())
    }
}

pub(crate) async fn not_found() -> Problem {
    Problem::not_found()
}

pub(crate) async fn method_not_allowed() -> Problem {
    Problem::new(StatusCode::METHOD_NOT_ALLOWED, "This cannot be done here.")
}
