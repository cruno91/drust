#![allow(clippy::unwrap_used)]

use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use async_trait::async_trait;
use drust_auth::{Account, Permission, PermissionId, Role, RoleId, Roles, UserId};
use drust_core::{Error, FieldType, FieldValue, Plugin, Result as CoreResult};
use drust_entity::{Content, ContentType, Vocabulary};
use drust_extend::{AdminLink, Module, Modules, Requires, SiteDefinition, built_in_modules};
use drust_layout::{BlockContent, BlockType, Known, Layout, Viewer};
use drust_media::MediaLibrary;
use drust_system::{CheckResult, ScheduledTask, Severity, StatusCheck, System};
use drust_views::Views;
use serde_json::{Value, json};
use sqlx::PgPool;

const WEATHER: PermissionId = PermissionId::new("view the weather");

/// A module that adds one of everything.
struct Weather {
    runs: Arc<AtomicUsize>,
}

struct Temperature;

impl Plugin for Temperature {
    fn id(&self) -> &str {
        "temperature"
    }
    fn label(&self) -> &str {
        "Temperature"
    }
}

impl FieldType for Temperature {
    fn validate(&self, value: &FieldValue) -> CoreResult<()> {
        match value {
            FieldValue::Float(_) => Ok(()),
            _ => Err(Error::InvalidField("Enter a number.".into())),
        }
    }
    fn widget(&self) -> &str {
        "TextInput"
    }
    fn formatter(&self) -> &str {
        "Text"
    }
}

struct Forecast;

impl Plugin for Forecast {
    fn id(&self) -> &str {
        "forecast"
    }
    fn label(&self) -> &str {
        "Forecast"
    }
}

#[async_trait]
impl BlockType for Forecast {
    fn check(&self, _: &Known, settings: Value) -> drust_entity::Result<Value> {
        Ok(settings)
    }
    async fn build(
        &self,
        _: &Layout,
        _: &Value,
        _: Viewer<'_>,
    ) -> drust_entity::Result<BlockContent> {
        Ok(BlockContent {
            component: "Text",
            props: Some(json!({ "html": "<p>Sunny</p>" })),
            cache: drust_core::CacheMetadata::default(),
        })
    }
}

struct Sunny;

#[async_trait]
impl StatusCheck for Sunny {
    async fn check(&self) -> Vec<CheckResult> {
        vec![CheckResult::new("Weather", Severity::Fine, "Sunny.")]
    }
}

struct Measure(Arc<AtomicUsize>);

#[async_trait]
impl ScheduledTask for Measure {
    fn name(&self) -> &str {
        "measure the weather"
    }
    fn every(&self) -> Duration {
        Duration::from_secs(60)
    }
    async fn run(&self) -> drust_system::Result<()> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

impl Module for Weather {
    fn id(&self) -> &str {
        "weather"
    }
    fn label(&self) -> &str {
        "Weather"
    }
    fn permissions(&self, site: &SiteDefinition) -> Vec<Permission> {
        // One for the site, and one for each content type.
        let own = Permission {
            id: WEATHER,
            title: "View the weather".into(),
            provider: "weather".into(),
            restricted: false,
        };
        let per_type = site.types.iter().map(|content_type| Permission {
            id: format!("view the weather of {}", content_type.id).into(),
            title: format!("{}: view the weather", content_type.label),
            provider: "weather".into(),
            restricted: false,
        });
        std::iter::once(own).chain(per_type).collect()
    }
    fn field_types(&self) -> Vec<Arc<dyn FieldType>> {
        vec![Arc::new(Temperature)]
    }
    fn block_types(&self) -> Vec<Arc<dyn BlockType>> {
        vec![Arc::new(Forecast)]
    }
    fn admin_links(&self) -> Vec<AdminLink> {
        vec![AdminLink::new("Weather", "/admin/weather", WEATHER)]
    }
    fn status_checks(&self) -> Vec<Arc<dyn StatusCheck>> {
        vec![Arc::new(Sunny)]
    }
    fn scheduled_tasks(&self) -> Vec<Arc<dyn ScheduledTask>> {
        vec![Arc::new(Measure(self.runs.clone()))]
    }
}

fn modules(db: &PgPool, runs: &Arc<AtomicUsize>) -> Modules {
    let mut all = built_in_modules(db);
    all.push(Arc::new(Weather { runs: runs.clone() }));
    Modules::new(all).unwrap()
}

fn site() -> SiteDefinition {
    SiteDefinition {
        types: vec![ContentType {
            preview_url: None,
            id: "article".into(),
            label: "Article".into(),
            workflow: None,
            fields: vec![],
            ..Default::default()
        }],
        vocabularies: vec![Vocabulary {
            id: "tags".into(),
            label: "Tags".into(),
        }],
        workflows: vec![],
    }
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn permissions_of_modules_depend_on_the_site(db: PgPool) {
    let modules = modules(&db, &Arc::default());
    let defined = modules.permissions(&site()).unwrap();
    let ids: Vec<_> = defined
        .iter()
        .map(|permission| permission.id.as_str())
        .collect();
    assert!(ids.contains(&"view the weather"));
    assert!(ids.contains(&"view the weather of article"));
    // And those of the built-in modules still are there.
    assert!(ids.contains(&"create article content"));
    assert!(ids.contains(&"administer views"));
    assert!(ids.contains(&"view site reports"));

    let without = modules.permissions(&SiteDefinition::default()).unwrap();
    assert!(without.contains(&WEATHER));
    assert!(!without.contains(&PermissionId::from(
        "view the weather of article".to_owned()
    )));
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn field_types_and_block_types_of_modules_are_in_the_registries(db: PgPool) {
    let modules = modules(&db, &Arc::default());
    let field_types = modules.field_types().unwrap();
    assert!(field_types.get("temperature").is_some());
    assert!(field_types.get("text").is_some());
    let block_types = modules.block_types().unwrap();
    assert!(block_types.get("forecast").is_some());
    assert!(block_types.get("menu").is_some());

    // A site made from them can use the new types.
    let content = Arc::new(Content::with_field_types(db.clone(), field_types));
    let views = Views::new(db.clone(), content.clone());
    let media = MediaLibrary::new(db.clone(), Arc::new(object_store::memory::InMemory::new()));
    let layout = Layout::with_block_types(db.clone(), content.clone(), views, media, block_types);
    assert!(content.field_types.get("temperature").is_some());
    assert!(layout.block_types.get("forecast").is_some());
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn admin_links_are_in_order_and_only_for_those_who_may_use_them(db: PgPool) {
    let modules = modules(&db, &Arc::default());
    let defined = modules.permissions(&site()).unwrap();
    let admin = RoleId::new("administrator").unwrap();
    let staff = RoleId::new("staff").unwrap();
    let mut roles = Roles::default();
    roles
        .add(Role::administrator(admin.clone(), "Administrator").unwrap())
        .unwrap();
    roles.add(Role::new(staff.clone(), "Staff")).unwrap();
    roles.grant(&staff, &WEATHER, &defined).unwrap();
    roles
        .grant(&staff, &PermissionId::new("administer views"), &defined)
        .unwrap();

    let labels = |role: RoleId| -> Vec<String> {
        let account = Account::user(UserId(1), [role]);
        let links = modules.admin_links(&roles.permissions_for(&account));
        links.into_iter().map(|link| link.label).collect()
    };
    // The links come in groups, in a fixed order, and a link that names no
    // group is under "Other", last.
    let administrator = Account::user(UserId(1), [admin.clone()]);
    let groups: Vec<String> = modules
        .admin_links(&roles.permissions_for(&administrator))
        .into_iter()
        .map(|link| link.group)
        .collect();
    let mut seen: Vec<&str> = groups.iter().map(String::as_str).collect();
    seen.dedup();
    assert_eq!(
        seen,
        [
            "Content",
            "Structure",
            "People",
            "Configuration",
            "Reports",
            "Other"
        ]
    );
    // Links without a weight come after those of the built-in modules.
    let all = labels(admin);
    assert_eq!(all[..2], ["Content", "Media"]);
    assert_eq!(all.last().unwrap(), "Weather");
    // "Content" is for those who can do something with content.
    assert_eq!(labels(staff), ["Views", "Weather"]);

    // Without permissions, only links for everyone are left. The server shows
    // the bar to people who are logged in.
    let anonymous = roles.permissions_for(&Account::anonymous());
    assert!(modules.admin_links(&anonymous).is_empty());
    let link = AdminLink::with("Home", "/", Requires::Always);
    assert!(link.is_allowed(&anonymous));
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn status_checks_and_scheduled_tasks_of_modules_are_used(db: PgPool) {
    let runs = Arc::new(AtomicUsize::new(0));
    let modules = modules(&db, &runs);
    let results = modules.status_checks().run().await;
    let titles: Vec<_> = results.iter().map(|result| result.title.as_str()).collect();
    assert!(titles.contains(&"Weather"), "{titles:?}");
    assert!(titles.contains(&"Database"), "{titles:?}");

    let mut system = System::new(db.clone());
    for task in modules.scheduled_tasks() {
        system.add_task(task);
    }
    system.tick().await.unwrap();
    assert_eq!(runs.load(Ordering::SeqCst), 1);
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn two_modules_cannot_share_an_id_or_a_permission(db: PgPool) {
    let runs = Arc::new(AtomicUsize::new(0));
    let twice = [
        Arc::new(Weather { runs: runs.clone() }) as Arc<dyn Module>,
        Arc::new(Weather { runs: runs.clone() }),
    ];
    assert!(matches!(
        Modules::new(twice),
        Err(drust_extend::Error::DuplicateModule(id)) if id == "weather"
    ));

    // The same permission from two modules.
    struct Rival;
    impl Module for Rival {
        fn id(&self) -> &str {
            "rival"
        }
        fn label(&self) -> &str {
            "Rival"
        }
        fn permissions(&self, _: &SiteDefinition) -> Vec<Permission> {
            vec![Permission {
                id: WEATHER,
                title: "Again".into(),
                provider: "rival".into(),
                restricted: false,
            }]
        }
    }
    let modules = modules(&db, &runs).with(Arc::new(Rival));
    assert!(modules.permissions(&site()).is_err());
    // Adding a module with an ID that exists replaces it.
    let replaced = modules.with(Arc::new(Rival));
    assert_eq!(
        replaced
            .iter()
            .filter(|module| module.id() == "rival")
            .count(),
        1
    );
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn pages_of_modules_are_collected_and_clashes_are_refused(db: PgPool) {
    use drust_extend::{Access, Method, Reply, Route};

    struct Pages(&'static str, Vec<(Method, &'static str)>);
    impl Module for Pages {
        fn id(&self) -> &str {
            self.0
        }
        fn label(&self) -> &str {
            self.0
        }
        fn routes(&self) -> Vec<Route> {
            let access = || Access::Permission(WEATHER);
            let handler = |_: drust_extend::Request| async { Ok(Reply::redirect("/")) };
            self.1
                .iter()
                .map(|(method, path)| match method {
                    Method::Get => Route::get(path, access(), handler),
                    Method::Post => Route::post(path, access(), handler),
                })
                .collect()
        }
    }
    let with = |pages: Vec<Arc<dyn Module>>| {
        let mut all = built_in_modules(&db);
        all.extend(pages);
        Modules::new(all).unwrap()
    };
    let get = |path| (Method::Get, path);

    // The page of the system module is among them, and one method per path is
    // not a clash.
    let ok = with(vec![
        Arc::new(Pages("a", vec![get("/w/{id}"), (Method::Post, "/w/{id}")])),
        Arc::new(Pages("b", vec![get("/w/{id}/edit")])),
    ]);
    let paths: Vec<_> = ok.routes().unwrap().into_iter().map(|r| r.path).collect();
    // Not counting the pages of the webhooks module.
    let ours = paths.iter().filter(|p| !p.starts_with("/admin/config/"));
    assert_eq!(ours.count(), 4);
    assert!(paths.contains(&"/admin/reports/logs".to_owned()));

    let clash = |a: Vec<_>, b: Vec<_>| {
        with(vec![Arc::new(Pages("a", a)), Arc::new(Pages("b", b))]).routes()
    };
    // The names of parts do not make paths different.
    let result = clash(vec![get("/w/{id}")], vec![get("/w/{slug}")]);
    assert!(matches!(
        result,
        Err(drust_extend::Error::DuplicateRoute(Method::Get, _))
    ));
    assert!(clash(vec![get("/w"), get("/w")], vec![]).is_err());
    for path in [
        "w",
        "/w/",
        "//evil",
        "/api",
        "/api/x",
        "/assets/a",
        "/files/a",
        "/w?x",
    ] {
        let result = with(vec![Arc::new(Pages("a", vec![get(path)]))]).routes();
        assert!(
            matches!(result, Err(drust_extend::Error::InvalidRoute(_))),
            "{path}"
        );
    }
    // The built-in page cannot be taken over by a module either.
    assert!(clash(vec![get("/admin/reports/logs")], vec![]).is_err());
}

#[test]
fn only_paths_of_the_site_are_redirect_targets() {
    use drust_extend::is_same_site_path;
    for good in ["/", "/a/b?c=d#e", "/admin/site"] {
        assert!(is_same_site_path(good), "{good}");
    }
    for bad in [
        "",
        "a",
        "//host",
        "/\\host",
        "https://host",
        "javascript:x",
        "/a\nb",
        "/a\\b",
    ] {
        assert!(!is_same_site_path(bad), "{bad:?}");
    }
}

#[sqlx::test(migrator = "drust_db::MIGRATOR")]
async fn content_made_by_the_modules_refuses_the_paths_of_their_pages(db: PgPool) {
    let modules = modules(&db, &Arc::default());
    let content = modules.content(db.clone()).unwrap();
    assert!(!content.reserved_paths.is_empty());
    assert!(content.reserved_paths.contains("/admin/reports/logs"));
}
