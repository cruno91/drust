//! Serves the pages that modules add.

use std::collections::BTreeMap;

use axum::{
    Extension, Router,
    body::Bytes,
    extract::{Query, RawPathParams, State},
    http::{HeaderMap, header},
    response::{IntoResponse, Redirect, Response},
    routing::{MethodRouter, get, post},
};
use rustpal_auth::AccountPermissions;
use rustpal_core::{PathError, ReservedPaths};
use rustpal_extend::{Method, Reply, Request, Route, is_same_site_path};
use serde_json::{Value, json};

use crate::{App, Error, Result, visitor::Visitor};

/// The routes of the site, which remembers their paths. A module may not use
/// one of them, and axum would stop the program with a panic if it did.
pub(crate) struct Routes {
    router: Router<App>,
    paths: ReservedPaths,
    /// What went wrong with a path of the site. Reported when the modules are added.
    error: Option<Error>,
}

impl Routes {
    pub fn new() -> Self {
        Self {
            router: Router::new(),
            paths: ReservedPaths::default(),
            error: None,
        }
    }

    pub fn route(mut self, path: &str, methods: MethodRouter<App>) -> Self {
        if self.paths.insert(path).is_err() {
            self.error.get_or_insert(Error::RouteTaken(path.to_owned()));
        }
        self.router = self.router.route(path, methods);
        self
    }

    /// Adds `routes`, which come from the modules.
    pub fn with_module_routes(mut self, routes: Vec<Route>) -> Result<Router<App>> {
        if let Some(error) = self.error.take() {
            return Err(error);
        }
        let mut by_path: Vec<(String, MethodRouter<App>)> = vec![];
        for route in routes {
            // The same check as the server makes, and not a comparison of
            // text, so that the server never has to refuse a path itself.
            // Pages with another method can have the same path.
            if !by_path.iter().any(|(path, _)| *path == route.path) {
                self.paths
                    .insert(&route.path)
                    .map_err(|error| match error {
                        PathError::Conflict(path) => Error::RouteTaken(path),
                        PathError::Invalid(path) => {
                            rustpal_extend::Error::InvalidRoute(path).into()
                        }
                    })?;
            }
            let path = route.path.clone();
            let methods = serve(route);
            // Pages with the same path and another method share a router. The
            // modules have already refused two pages with the same method.
            match by_path.iter_mut().find(|(other, _)| *other == path) {
                Some((_, existing)) => *existing = std::mem::take(existing).merge(methods),
                None => by_path.push((path, methods)),
            }
        }
        for (path, methods) in by_path {
            self.router = self.router.route(&path, methods);
        }
        Ok(self.router)
    }
}

/// The code that runs for one page of a module.
fn serve(route: Route) -> MethodRouter<App> {
    let method = route.method;
    let handler = move |State(app): State<App>,
                        Extension(visitor): Extension<Visitor>,
                        headers: HeaderMap,
                        params: RawPathParams,
                        Query(query): Query<BTreeMap<String, String>>,
                        body: Bytes| {
        let route = route.clone();
        async move { run(&route, &app, &visitor, &headers, &params, query, &body).await }
    };
    match method {
        Method::Get => get(handler),
        Method::Post => post(handler),
    }
}

/// The access that the route needs is checked here, before the code of the
/// module runs.
async fn run(
    route: &Route,
    app: &App,
    visitor: &Visitor,
    headers: &HeaderMap,
    params: &RawPathParams,
    query: BTreeMap<String, String>,
    body: &Bytes,
) -> Result<Response> {
    if !route.requires.is_allowed(&visitor.permissions) {
        return Err(Error::Denied);
    }
    let body = if body.is_empty() {
        json!({})
    } else if !is_json(headers) {
        return Err(Error::NotJson);
    } else {
        serde_json::from_slice::<Value>(body)?
    };
    let request = Request {
        account: visitor.account.clone(),
        permissions: visitor.permissions.clone(),
        db: app.db.clone(),
        params: params
            .iter()
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .collect(),
        query,
        body,
    };
    let reply = route.handler.handle(request).await?;
    into_response(visitor, reply)
}

fn is_json(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .is_some_and(|kind| kind.trim().eq_ignore_ascii_case("application/json"))
}

fn into_response(visitor: &Visitor, reply: Reply) -> Result<Response> {
    Ok(match reply {
        Reply::Page { component, props } => visitor.page(&component, props),
        Reply::Sensitive { component, props } => visitor.sensitive(&component, props),
        Reply::Invalid {
            component,
            props,
            errors,
        } => visitor.invalid(&component, props, &errors),
        Reply::Redirect(target) if is_same_site_path(&target) => {
            Redirect::to(&encode(&target)).into_response()
        }
        Reply::Redirect(target) => return Err(Error::BadRedirect(target)),
        Reply::Cached {
            component,
            props,
            cache,
        } => {
            // The page depends on who may see it, as built-in pages do. Without
            // this, it would be served from the cache after they lose access.
            let cache = cache.merge(AccountPermissions::cache_metadata());
            visitor.show_cached(&component, props, cache)
        }
    })
}

/// Writes the characters that cannot be in a header as `%XX`.
fn encode(path: &str) -> String {
    let mut encoded = String::new();
    for byte in path.bytes() {
        if byte.is_ascii() {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}
