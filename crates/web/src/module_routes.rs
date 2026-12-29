//! Serves the pages that modules add.

use std::collections::BTreeMap;

use axum::{
    Extension, Router,
    body::Bytes,
    extract::{Query, RawPathParams},
    response::{IntoResponse, Redirect, Response},
    routing::{MethodRouter, get, post},
};
use rustpal_extend::{Method, Reply, Request, Route, is_same_site_path, normalize_path};
use serde_json::{Value, json};

use crate::{App, Error, Result, visitor::Visitor};

/// The routes of the site, which remembers their paths. A module may not use
/// one of them, and axum would stop the program with a panic if it did.
pub(crate) struct Routes {
    router: Router<App>,
    paths: Vec<String>,
}

impl Routes {
    pub fn new() -> Self {
        Self {
            router: Router::new(),
            paths: vec![],
        }
    }

    pub fn route(mut self, path: &str, methods: MethodRouter<App>) -> Self {
        self.paths.push(normalize_path(path));
        self.router = self.router.route(path, methods);
        self
    }

    /// Adds `routes`, which come from the modules.
    pub fn with_module_routes(mut self, routes: Vec<Route>) -> Result<Router<App>> {
        let mut by_path: Vec<(String, MethodRouter<App>)> = vec![];
        for route in routes {
            if self.paths.contains(&normalize_path(&route.path)) {
                return Err(Error::RouteTaken(route.path));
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
    let handler = move |Extension(visitor): Extension<Visitor>,
                        params: RawPathParams,
                        Query(query): Query<BTreeMap<String, String>>,
                        body: Bytes| {
        let route = route.clone();
        async move { run(&route, &visitor, &params, query, &body).await }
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
    visitor: &Visitor,
    params: &RawPathParams,
    query: BTreeMap<String, String>,
    body: &Bytes,
) -> Result<Response> {
    if !route.requires.is_allowed(&visitor.permissions) {
        return Err(Error::Denied);
    }
    let body = if body.is_empty() {
        json!({})
    } else {
        serde_json::from_slice::<Value>(body)?
    };
    let request = Request {
        account: visitor.account.clone(),
        permissions: visitor.permissions.clone(),
        db: visitor.db.clone(),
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

fn into_response(visitor: &Visitor, reply: Reply) -> Result<Response> {
    Ok(match reply {
        Reply::Page { component, props } => visitor.page(&component, props),
        Reply::Invalid {
            component,
            props,
            errors,
        } => visitor.invalid(&component, props, &errors),
        Reply::Redirect(target) if is_same_site_path(&target) => {
            Redirect::to(&target).into_response()
        }
        Reply::Redirect(target) => return Err(Error::BadRedirect(target)),
        Reply::Cached {
            component,
            props,
            cache,
        } => visitor.show_cached(&component, props, cache),
    })
}
