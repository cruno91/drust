//! An example module: one page, at `/hello`, that anyone who may see content
//! may see. Its Svelte file is in `pages/`.

use drust::core::CacheMetadata;
use drust::entity::ACCESS_CONTENT;
use drust::extend::{Access, Module, Reply, Request, Route, RouteError};
use serde_json::json;

pub struct Hello;

impl Module for Hello {
    fn id(&self) -> &str {
        "hello"
    }

    fn label(&self) -> &str {
        "Hello"
    }

    fn routes(&self) -> Vec<Route> {
        vec![Route::get("/hello", Access::Permission(ACCESS_CONTENT), hello)]
    }

    fn pages_dir(&self) -> Option<&'static str> {
        Some(concat!(env!("CARGO_MANIFEST_DIR"), "/pages"))
    }
}

async fn hello(_: Request) -> Result<Reply, RouteError> {
    // `hello/Hello` is `pages/Hello.svelte` of the module `hello`. The page is
    // the same for everyone, so it may be cached (and rendered on the server)
    // for visitors without an account. A page that shows data would add the
    // data's cache tags.
    Ok(Reply::cached(
        "hello/Hello",
        json!({ "greeting": "Hello from a module" }),
        CacheMetadata::default(),
    ))
}
