//! The module of webhooks: the pages that administrators use, and the parts
//! that send.

use std::{collections::BTreeMap, sync::Arc};

use drust_auth::Permission;
use drust_core::{ContentEventKind, ContentSubscriber};
use drust_entity::Content;
use drust_system::{JobHandler, ScheduledTask, StatusCheck};
use drust_webhooks::{
    ADMINISTER_WEBHOOKS, Deliver, Error, Form, Prune, Subscriber, WebhookStatus, Webhooks,
};
use serde_json::{Value, json};

use crate::{
    Access, AdminLink, LinkGroup, Module, Reply, Request, Requires, Route, RouteError,
    SiteDefinition,
};

/// The module of webhooks, with `SECRET_KEY` and `WEBHOOKS_ALLOW_PRIVATE` taken
/// from the environment.
pub fn webhooks(db: &sqlx::PgPool) -> Arc<dyn Module> {
    Arc::new(WebhookModule(Webhooks::from_env(db.clone())))
}

/// The same with the settings chosen by the caller.
pub fn webhooks_with(webhooks: Webhooks) -> Arc<dyn Module> {
    Arc::new(WebhookModule(webhooks))
}

struct WebhookModule(Webhooks);

const LIST: &str = "/admin/config/webhooks";

impl Module for WebhookModule {
    fn id(&self) -> &str {
        "webhooks"
    }
    fn label(&self) -> &str {
        "Webhooks"
    }
    fn permissions(&self, _: &SiteDefinition) -> Vec<Permission> {
        drust_webhooks::permissions()
    }
    fn admin_links(&self) -> Vec<AdminLink> {
        vec![
            AdminLink::with("Webhooks", LIST, Requires::Permission(ADMINISTER_WEBHOOKS))
                .weight(150)
                .group(LinkGroup::Configuration),
        ]
    }
    fn status_checks(&self) -> Vec<Arc<dyn StatusCheck>> {
        vec![WebhookStatus::handler(&self.0)]
    }
    fn scheduled_tasks(&self) -> Vec<Arc<dyn ScheduledTask>> {
        vec![Arc::new(Prune(self.0.clone()))]
    }
    fn job_handlers(&self) -> Vec<Arc<dyn JobHandler>> {
        vec![Deliver::handler(&self.0)]
    }
    fn content_subscribers(&self) -> Vec<Arc<dyn ContentSubscriber>> {
        vec![Arc::new(Subscriber(self.0.clone()))]
    }
    fn routes(&self) -> Vec<Route> {
        let hooks = &self.0;
        let access = || Access::Permission(ADMINISTER_WEBHOOKS);
        // Each route gets its own copy, because a handler owns what it uses.
        macro_rules! page {
            ($method:ident, $path:expr, $function:ident) => {{
                let hooks = hooks.clone();
                Route::$method($path, access(), move |request: Request| {
                    let hooks = hooks.clone();
                    async move { $function(&hooks, request).await }
                })
            }};
        }
        vec![
            page!(get, LIST, list),
            page!(get, "/admin/config/add-webhook", add_form),
            page!(post, "/admin/config/add-webhook", add),
            page!(get, "/admin/config/webhooks/{id}", edit_form),
            page!(post, "/admin/config/webhooks/{id}", edit),
            page!(get, "/admin/config/webhooks/{id}/secret", back_to_webhook),
            page!(post, "/admin/config/webhooks/{id}/secret", new_secret),
            page!(post, "/admin/config/webhooks/{id}/test", test),
            page!(post, "/admin/config/webhooks/{id}/delete", delete),
        ]
    }
}

type Outcome = Result<Reply, RouteError>;

fn fail(error: Error) -> RouteError {
    match error {
        Error::NotFound => RouteError::NotFound,
        Error::Database(error) => RouteError::Database(error),
        Error::System(error) => RouteError::System(error),
        // Not a mistake of the person, and without anything secret in it.
        other => RouteError::System(drust_system::Error::Core(drust_core::Error::InvalidField(
            other.to_string(),
        ))),
    }
}

fn id(request: &Request) -> Result<i64, RouteError> {
    request
        .params
        .get("id")
        .and_then(|id| id.parse().ok())
        .ok_or(RouteError::NotFound)
}

fn events() -> Value {
    let label = |kind: ContentEventKind| match kind {
        ContentEventKind::Created => "Content is added",
        ContentEventKind::Updated => "Content is changed",
        ContentEventKind::Published => "Content is published",
        ContentEventKind::Unpublished => "Content is unpublished",
        ContentEventKind::Deleted => "Content is deleted",
    };
    ContentEventKind::ALL
        .iter()
        .map(|kind| json!({ "name": kind.name(), "label": label(*kind) }))
        .collect()
}

/// What every page of webhooks tells about the state of the site.
async fn context(hooks: &Webhooks, request: &Request) -> Result<Value, RouteError> {
    let types = Content::new(request.db.clone())?.types().await?;
    let types: Vec<_> = types
        .iter()
        .map(|kind| json!({ "id": kind.id, "label": kind.label }))
        .collect();
    let problem = match hooks.key() {
        drust_webhooks::Key::Ready(_) => None,
        drust_webhooks::Key::Missing => Some("Webhooks are off. Set SECRET_KEY to turn them on."),
        drust_webhooks::Key::Invalid => {
            Some("Webhooks are off, because SECRET_KEY is not 32 random bytes in base64.")
        }
    };
    Ok(json!({ "events": events(), "types": types, "off": problem }))
}

fn merge(mut props: Value, more: Value) -> Value {
    if let (Some(props), Value::Object(more)) = (props.as_object_mut(), more) {
        props.extend(more);
    }
    props
}

async fn list(hooks: &Webhooks, request: Request) -> Outcome {
    let mut shown = vec![];
    for webhook in hooks.list().await.map_err(fail)? {
        let last = hooks.deliveries(webhook.id, 1).await.map_err(fail)?;
        shown.push(json!({ "webhook": webhook, "last": last.first() }));
    }
    let props = json!({ "webhooks": shown, "off": context(hooks, &request).await?["off"] });
    Ok(Reply::page("AdminWebhooks", props))
}

async fn add_form(hooks: &Webhooks, request: Request) -> Outcome {
    let props = merge(json!({ "webhook": null }), context(hooks, &request).await?);
    Ok(Reply::page("AdminWebhook", props))
}

fn form(request: &Request) -> Form {
    serde_json::from_value(request.body.clone()).unwrap_or(Form {
        label: String::new(),
        url: String::new(),
        events: vec![],
        content_types: vec![],
        active: true,
    })
}

async fn invalid(
    hooks: &Webhooks,
    request: &Request,
    webhook: Value,
    errors: BTreeMap<String, String>,
) -> Outcome {
    let props = merge(
        json!({ "webhook": webhook }),
        context(hooks, request).await?,
    );
    Ok(Reply::invalid("AdminWebhook", props, errors))
}

async fn add(hooks: &Webhooks, request: Request) -> Outcome {
    let changed = form(&request);
    match hooks.create(&changed).await {
        // The only time that the secret is shown.
        Ok((webhook, secret)) => Ok(Reply::sensitive(
            "AdminWebhookSecret",
            json!({ "webhook": webhook, "secret": secret }),
        )),
        Err(Error::Invalid(errors)) => invalid(hooks, &request, json!(null), errors).await,
        Err(Error::Off) => {
            let errors = BTreeMap::from([("label".to_owned(), Error::Off.to_string())]);
            invalid(hooks, &request, json!(null), errors).await
        }
        Err(error) => Err(fail(error)),
    }
}

/// The page of one webhook again, with a message at the top of the form.
async fn refused(hooks: &Webhooks, request: &Request, id: i64, error: Error) -> Outcome {
    let webhook = hooks.get(id).await.map_err(fail)?;
    let deliveries = hooks.deliveries(id, 20).await.map_err(fail)?;
    let props = merge(
        json!({ "webhook": webhook, "deliveries": deliveries }),
        context(hooks, request).await?,
    );
    let errors = BTreeMap::from([("form".to_owned(), error.to_string())]);
    Ok(Reply::invalid("AdminWebhook", props, errors))
}

async fn edit_form(hooks: &Webhooks, request: Request) -> Outcome {
    let id = id(&request)?;
    let webhook = hooks.get(id).await.map_err(fail)?;
    let deliveries = hooks.deliveries(id, 20).await.map_err(fail)?;
    let tested = request.query.contains_key("tested");
    let props = merge(
        json!({ "webhook": webhook, "deliveries": deliveries, "tested": tested }),
        context(hooks, &request).await?,
    );
    Ok(Reply::page("AdminWebhook", props))
}

async fn edit(hooks: &Webhooks, request: Request) -> Outcome {
    let id = id(&request)?;
    let webhook = hooks.get(id).await.map_err(fail)?;
    match hooks.update(id, &form(&request)).await {
        Ok(()) => Ok(Reply::redirect(LIST)),
        Err(Error::Invalid(errors)) => {
            let deliveries = hooks.deliveries(id, 20).await.map_err(fail)?;
            let props = merge(
                json!({ "webhook": webhook, "deliveries": deliveries }),
                context(hooks, &request).await?,
            );
            Ok(Reply::invalid("AdminWebhook", props, errors))
        }
        Err(Error::Off) => refused(hooks, &request, id, Error::Off).await,
        Err(error) => Err(fail(error)),
    }
}

async fn new_secret(hooks: &Webhooks, request: Request) -> Outcome {
    let id = id(&request)?;
    let webhook = hooks.get(id).await.map_err(fail)?;
    let secret = match hooks.new_secret(id).await {
        Ok(secret) => secret,
        Err(Error::Off) => return refused(hooks, &request, id, Error::Off).await,
        Err(error) => return Err(fail(error)),
    };
    Ok(Reply::sensitive(
        "AdminWebhookSecret",
        json!({ "webhook": webhook, "secret": secret }),
    ))
}

/// The page with a new secret answers a form. Opened again, on a reload or
/// going back where the history kept no copy of the secret, its address leads
/// to the webhook's page. It makes no secret and changes nothing.
async fn back_to_webhook(hooks: &Webhooks, request: Request) -> Outcome {
    let id = id(&request)?;
    hooks.get(id).await.map_err(fail)?;
    Ok(Reply::redirect(&format!("{LIST}/{id}")))
}

async fn test(hooks: &Webhooks, request: Request) -> Outcome {
    let id = id(&request)?;
    match hooks.send_test(id).await {
        Ok(_) => {}
        Err(Error::Off) => return refused(hooks, &request, id, Error::Off).await,
        Err(error) => return Err(fail(error)),
    }
    Ok(Reply::redirect(&format!("{LIST}/{id}?tested=1")))
}

async fn delete(hooks: &Webhooks, request: Request) -> Outcome {
    hooks.delete(id(&request)?).await.map_err(fail)?;
    Ok(Reply::redirect(LIST))
}
