use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
};

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("You do not have access to this page.")]
    Denied,
    #[error("This page does not exist.")]
    NotFound,
    #[error(transparent)]
    Auth(#[from] rustpal_auth::Error),
    #[error(transparent)]
    Entity(#[from] rustpal_entity::Error),
    #[error(transparent)]
    Media(rustpal_media::Error),
    #[error(transparent)]
    System(#[from] rustpal_system::Error),
    #[error(transparent)]
    Module(#[from] rustpal_extend::Error),
    #[error(transparent)]
    Core(#[from] rustpal_core::Error),
    #[error("the path of a module page is already used by the site: {0}")]
    RouteTaken(String),
    #[error("a module page tried to send the visitor to another site: {0}")]
    BadRedirect(String),
    #[error("Send the data as JSON.")]
    NotJson,
    #[error("This job cannot be tried again. Repeat what caused it instead.")]
    NotRetryable,
    #[error("Text cannot contain the NUL character.")]
    NulCharacter,
    #[error("This is too large to send.")]
    TooLarge,
    #[error("The request could not be read.")]
    Unreadable,
    #[error("database query failed")]
    Database(#[from] sqlx::Error),
    #[error("could not process JSON")]
    Json(#[from] serde_json::Error),
    #[error("could not set up page rendering")]
    Renderer(#[from] reqwest::Error),
    #[error("could not load the built frontend")]
    Frontend(#[source] std::io::Error),
}

/// Attached to a failed response, so that it can be shown as a page.
#[derive(Clone)]
pub(crate) struct Failure(pub String);

impl Error {
    fn status(&self) -> StatusCode {
        use rustpal_auth::Error as Auth;
        use rustpal_entity::Error as Entity;
        match self {
            Self::Denied | Self::Entity(Entity::Denied) => StatusCode::FORBIDDEN,
            Self::NotFound | Self::Entity(Entity::NotFound | Entity::UnknownType(_)) => {
                StatusCode::NOT_FOUND
            }
            Self::NotJson => StatusCode::UNSUPPORTED_MEDIA_TYPE,
            Self::NulCharacter | Self::Unreadable => StatusCode::BAD_REQUEST,
            Self::TooLarge => StatusCode::PAYLOAD_TOO_LARGE,
            Self::NotRetryable => StatusCode::UNPROCESSABLE_ENTITY,
            Self::Entity(Entity::Conflict) => StatusCode::CONFLICT,
            Self::Entity(Entity::Invalid(_)) => StatusCode::UNPROCESSABLE_ENTITY,
            Self::Auth(Auth::Password(_) | Auth::Task(_) | Auth::Database(_)) => {
                StatusCode::INTERNAL_SERVER_ERROR
            }
            Self::Auth(_) => StatusCode::UNPROCESSABLE_ENTITY,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let status = self.status();
        let message = if status.is_server_error() {
            // The details are for the log, not for visitors.
            tracing::error!(error = ?self, "request failed");
            "Something went wrong.".to_owned()
        } else if status == StatusCode::NOT_FOUND {
            Self::NotFound.to_string()
        } else {
            self.to_string()
        };
        let mut response = (status, message.clone()).into_response();
        response.extensions_mut().insert(Failure(message));
        response
    }
}

impl From<rustpal_extend::RouteError> for Error {
    fn from(error: rustpal_extend::RouteError) -> Self {
        use rustpal_extend::RouteError as Route;
        match error {
            Route::Denied => Self::Denied,
            Route::NotFound => Self::NotFound,
            Route::Entity(error) => Self::Entity(error),
            Route::Auth(error) => Self::Auth(error),
            Route::System(error) => Self::System(error),
            Route::Database(error) => Self::Database(error),
        }
    }
}

impl From<rustpal_media::Error> for Error {
    fn from(error: rustpal_media::Error) -> Self {
        match error {
            rustpal_media::Error::Entity(error) => Self::Entity(error),
            error => Self::Media(error),
        }
    }
}
