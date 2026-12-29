#![allow(clippy::unwrap_used)]

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use rustpal_core::{ContentEvent, ContentSubscriber, Plugin, SubscriberError};
use rustpal_entity::{ContentType, Node, State};
use rustpal_extend::{Module, Modules};
use rustpal_system::System;
use sqlx::PgPool;

struct Recorder {
    id: &'static str,
    only: Option<&'static str>,
    fails: bool,
    seen: Arc<Mutex<Vec<ContentEvent>>>,
}

impl Plugin for Recorder {
    fn id(&self) -> &str {
        self.id
    }
    fn label(&self) -> &str {
        self.id
    }
}

#[async_trait]
impl ContentSubscriber for Recorder {
    fn wants(&self, event: &ContentEvent) -> bool {
        self.only.is_none_or(|kind| event.content_type == kind)
    }
    async fn handle(&self, event: &ContentEvent) -> Result<(), SubscriberError> {
        if self.fails {
            return Err(SubscriberError("down".into()));
        }
        self.seen.lock().unwrap().push(event.clone());
        Ok(())
    }
}

struct Listening(Vec<Arc<dyn ContentSubscriber>>);

impl Module for Listening {
    fn id(&self) -> &str {
        "listening"
    }
    fn label(&self) -> &str {
        "Listening"
    }
    fn content_subscribers(&self) -> Vec<Arc<dyn ContentSubscriber>> {
        self.0.clone()
    }
}

fn recorder(
    id: &'static str,
    only: Option<&'static str>,
    fails: bool,
    seen: &Arc<Mutex<Vec<ContentEvent>>>,
) -> Arc<dyn ContentSubscriber> {
    Arc::new(Recorder {
        id,
        only,
        fails,
        seen: seen.clone(),
    })
}

async fn run(db: &PgPool, modules: &Modules) {
    let mut system = System::new(db.clone());
    for handler in modules.content_event_handlers(db).unwrap() {
        system.register_job(handler).unwrap();
    }
    // The first round fans out, the second delivers.
    system.tick().await.unwrap();
    system.tick().await.unwrap();
}

async fn publish(db: &PgPool, modules: &Modules, kind: &str) {
    let content = modules.content(db.clone()).unwrap();
    content
        .create_type(&ContentType {
            preview_url: None,
            id: kind.into(),
            label: kind.into(),
            workflow: None,
            fields: vec![],
            ..Default::default()
        })
        .await
        .unwrap();
    let mut node = Node::new(kind, None);
    node.title = "Hello".into();
    node.state = State::published();
    content.save(node, None).await.unwrap();
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_module_receives_the_event_of_a_saved_page(db: PgPool) {
    let seen = Arc::default();
    let module = Listening(vec![recorder("all", None, false, &seen)]);
    let modules = Modules::new([Arc::new(module) as Arc<dyn Module>]).unwrap();
    publish(&db, &modules, "page").await;
    run(&db, &modules).await;
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].content_type, "page");
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_subscriber_gets_only_the_events_it_wants(db: PgPool) {
    let seen = Arc::default();
    let module = Listening(vec![recorder("articles", Some("article"), false, &seen)]);
    let modules = Modules::new([Arc::new(module) as Arc<dyn Module>]).unwrap();
    publish(&db, &modules, "page").await;
    run(&db, &modules).await;
    assert!(seen.lock().unwrap().is_empty());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn one_failing_subscriber_does_not_stop_another(db: PgPool) {
    let seen = Arc::default();
    let module = Listening(vec![
        recorder("broken", None, true, &seen),
        recorder("fine", None, false, &seen),
    ]);
    let modules = Modules::new([Arc::new(module) as Arc<dyn Module>]).unwrap();
    publish(&db, &modules, "page").await;
    run(&db, &modules).await;
    assert_eq!(seen.lock().unwrap().len(), 1);
    // The failing one waits for its next try.
    let waiting = sqlx::query_scalar!(
        "SELECT count(*) FROM jobs WHERE kind = 'content.event:broken' AND attempts > 0"
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(waiting, Some(1));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn two_subscribers_with_the_same_id_are_refused(db: PgPool) {
    let seen = Arc::default();
    let module = Listening(vec![
        recorder("same", None, false, &seen),
        recorder("same", None, false, &seen),
    ]);
    let modules = Modules::new([Arc::new(module) as Arc<dyn Module>]).unwrap();
    assert!(modules.content_event_handlers(&db).is_err());
}
