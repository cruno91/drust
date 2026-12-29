#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use object_store::memory::InMemory;
use rustpal_auth::{Role, RoleId, Roles, User};
use rustpal_entity::{Content, ContentType, Node, State, Vocabulary};
use rustpal_extend::{Access, Module, Modules, Reply, Route, built_in_modules};
use rustpal_layout::{Layout, LinkTarget, MenuLink};
use rustpal_media::MediaLibrary;
use rustpal_transfer::{Items, Report, Snapshot, import};
use rustpal_views::Views;
use serde_json::{Value, json};
use sqlx::PgPool;

/// A module with pages.
struct Pages(Vec<&'static str>);

impl Module for Pages {
    fn id(&self) -> &str {
        "pages"
    }
    fn label(&self) -> &str {
        "Pages"
    }
    fn routes(&self) -> Vec<Route> {
        let access = || Access::Check(|_| true);
        let page = |_: rustpal_extend::Request| async { Ok(Reply::redirect("/")) };
        self.0
            .iter()
            .map(|path| Route::get(path, access(), page))
            .collect()
    }
}

struct Site {
    db: PgPool,
    content: Arc<Content>,
    layout: Layout,
    modules: Modules,
}

impl Site {
    /// A site with a content type, a vocabulary and an administrator.
    async fn new(db: PgPool) -> Self {
        Self::with_pages(db, vec![]).await
    }

    /// Like `new`, with modules that have these pages. The content is made
    /// without them, as a caller that forgets them would.
    async fn with_pages(db: PgPool, paths: Vec<&'static str>) -> Self {
        let content = Arc::new(Content::new(db.clone()).unwrap());
        let views = Views::new(db.clone(), content.clone());
        let media = MediaLibrary::new(db.clone(), Arc::new(InMemory::new()));
        let layout = Layout::new(db.clone(), content.clone(), views, media).unwrap();
        let tags = Vocabulary {
            id: "tags".into(),
            label: "Tags".into(),
        };
        content.create_vocabulary(&tags).await.unwrap();
        let page = ContentType {
            preview_url: None,
            id: "page".into(),
            label: "Page".into(),
            workflow: None,
            fields: vec![],
            ..Default::default()
        };
        content.create_type(&page).await.unwrap();
        let admin = RoleId::new("administrator").unwrap();
        let role = Role::administrator(admin.clone(), "Administrator").unwrap();
        Roles::update(&db, |roles| roles.add(role)).await.unwrap();
        User::create(&db, "ada", "correct horse", &[admin])
            .await
            .unwrap();
        let mut all = built_in_modules(&db);
        all.push(Arc::new(Pages(paths)));
        let modules = Modules::new(all).unwrap();
        Self {
            db,
            content,
            layout,
            modules,
        }
    }

    async fn items(&self) -> Items {
        Snapshot::take(&mut self.db.acquire().await.unwrap())
            .await
            .unwrap()
            .items
    }

    async fn check(&self, items: &Items) -> Report {
        self.check_with_key(items, true).await
    }

    async fn check_with_key(&self, items: &Items, secret_key_set: bool) -> Report {
        let result = import(
            &self.db,
            &self.content,
            &self.layout,
            &self.modules,
            items,
            None,
            secret_key_set,
        )
        .await
        .unwrap();
        assert!(!result.1);
        result.0
    }

    async fn import(&self, items: &Items) -> Report {
        let report = self.check(items).await;
        let confirmed = Some(&report);
        let result = import(
            &self.db,
            &self.content,
            &self.layout,
            &self.modules,
            items,
            confirmed,
            true,
        )
        .await
        .unwrap();
        assert!(result.1, "{report}");
        report
    }
}

fn view(term: Value) -> Value {
    json!({
        "id": "news",
        "label": "News",
        "path": "/news",
        "permission": null,
        "content_type": "page",
        "display": { "type": "teasers" },
        "group_by": null,
        "exposed": [],
        "filters": [{ "test": "tagged", "term": term }],
        "sort": { "by": "created", "descending": true },
        "page_size": 10,
    })
}

fn names(changes: &[rustpal_transfer::Change]) -> Vec<&str> {
    changes.iter().map(|change| change.name.as_str()).collect()
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_site_becomes_the_same_as_the_files(db: PgPool) {
    let site = Site::new(db).await;
    let mut items = site.items().await;
    let rust = json!({ "vocabulary": "tags", "name": "Rust" });
    items.insert("view.news".into(), view(rust));
    let editor =
        json!({ "label": "Editor", "is_admin": false, "permissions": ["edit any page content"] });
    items.insert("role.editor".into(), editor);
    items.remove("menu.main");
    items.insert("blocks".into(), json!([]));

    let report = site.check(&items).await;
    assert_eq!(
        site.layout.menus().await.unwrap().len(),
        1,
        "a dry run changed the site"
    );
    assert_eq!(names(&report.added), ["role.editor", "view.news"]);
    assert_eq!(report.added[0].details, ["gains: edit any page content"]);
    assert_eq!(names(&report.changed), ["blocks"]);
    assert_eq!(names(&report.deleted), ["menu.main"]);
    assert_eq!(report.notes, ["creates the term Rust in tags"]);

    site.import(&items).await;
    assert_eq!(site.items().await, items);
    assert!(!site.check(&items).await.has_changes());
    assert_eq!(site.content.terms("tags").await.unwrap().len(), 1);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn links_lead_to_the_same_content_or_are_left_out(db: PgPool) {
    let site = Site::new(db).await;
    let mut node = Node::new("page", None);
    node.title = "About".into();
    node.state = State::published();
    let id = site.content.save(node, None).await.unwrap();
    let main = site.layout.menu("main").await.unwrap();
    let mut changed = main.clone();
    let target = LinkTarget::Node(id);
    changed.links.push(MenuLink {
        label: "About".into(),
        target,
        children: vec![],
    });
    site.layout.save_menu(Some(&main), &changed).await.unwrap();
    let items = site.items().await;

    site.layout.save_menu(Some(&changed), &main).await.unwrap();
    assert!(site.import(&items).await.notes.is_empty());
    assert_eq!(site.layout.menu("main").await.unwrap(), changed);

    let node = site.content.load(id).await.unwrap().unwrap();
    site.content.delete(&node).await.unwrap();
    assert_eq!(site.import(&items).await.notes.len(), 1);
    assert_eq!(site.layout.menu("main").await.unwrap(), main);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn nothing_is_saved_if_anything_is_wrong(db: PgPool) {
    let site = Site::new(db).await;
    let before = site.items().await;
    let mut items = before.clone();
    items.insert(
        "menu.new".into(),
        json!({ "id": "new", "label": "New", "links": [] }),
    );
    let mut wrong = view(json!({ "vocabulary": "tags", "name": "Rust" }));
    wrong["content_type"] = json!("missing");
    items.insert("view.news".into(), wrong);
    items.insert("package".into(), json!({}));
    let report = site.check(&items).await;
    assert_eq!(report.problems.len(), 1);
    items.remove("package");
    let report = site.check(&items).await;
    assert_eq!(report.problems, ["view.news: Choose a content type."]);
    let result = import(
        &site.db,
        &site.content,
        &site.layout,
        &site.modules,
        &items,
        Some(&report),
        true,
    )
    .await
    .unwrap();
    assert!(!result.1);
    assert_eq!(site.items().await, before);
    assert!(site.content.terms("tags").await.unwrap().is_empty());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn content_and_administrators_are_protected(db: PgPool) {
    let site = Site::new(db).await;
    let mut node = Node::new("page", None);
    node.title = "About".into();
    site.content.save(node, None).await.unwrap();
    let items = site.items().await;
    let without = |name: &str| {
        let mut items = items.clone();
        items.remove(name);
        items
    };
    for (name, problem) in [
        ("content_type.page", "still has content (1)"),
        ("role.administrator", "Nobody would be an administrator"),
        ("site", "not a whole site"),
    ] {
        let report = site.check(&without(name)).await;
        assert!(
            report.problems.iter().any(|found| found.contains(problem)),
            "{name}: {report}"
        );
    }
    assert_eq!(site.check(&Items::new()).await.problems.len(), 5);
    assert_eq!(
        names(&site.import(&without("vocabulary.tags")).await.deleted),
        ["vocabulary.tags"]
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn only_what_was_confirmed_is_saved(db: PgPool) {
    let site = Site::new(db).await;
    let mut items = site.items().await;
    items.insert("blocks".into(), json!([]));
    let confirmed = site.check(&items).await;
    let menu = rustpal_layout::Menu {
        id: "new".into(),
        label: "New".into(),
        links: vec![],
    };
    site.layout.save_menu(None, &menu).await.unwrap();
    let (report, saved) = import(
        &site.db,
        &site.content,
        &site.layout,
        &site.modules,
        &items,
        Some(&confirmed),
        true,
    )
    .await
    .unwrap();
    assert!(!saved);
    assert_eq!(names(&report.deleted), ["menu.new"]);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn settings_from_before_an_update_are_not_a_change(db: PgPool) {
    let site = Site::new(db).await;
    let mut items = site.items().await;
    let page = items
        .get_mut("content_type.page")
        .unwrap()
        .as_object_mut()
        .unwrap();
    // Exports from before workflows have `moderated` instead of a workflow.
    page.insert("moderated".into(), json!(false));
    assert!(!site.check(&items).await.has_changes());
    sqlx::query("UPDATE config SET data = data - 'moderated' WHERE name = 'content_type.page'")
        .execute(&site.db)
        .await
        .unwrap();
    assert!(!site.check(&items).await.has_changes());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn account_settings_are_moved_and_checked(db: PgPool) {
    let site = Site::new(db).await;
    let mut items = site.items().await;
    assert_eq!(items["accounts"]["registration"], "admins_only");

    items.insert(
        "accounts".into(),
        json!({ "registration": "visitors", "fields": [
            { "name": "bio", "label": "About you", "field_type": "long_text" }
        ] }),
    );
    let report = site.check(&items).await;
    assert_eq!(names(&report.changed), ["accounts"]);
    site.import(&items).await;
    let settings = site.content.account_settings().await.unwrap();
    assert_eq!(settings.fields.len(), 1);

    items.insert(
        "accounts".into(),
        json!({ "registration": "visitors", "fields": [
            { "name": "bio", "label": "About you", "field_type": "media" }
        ] }),
    );
    let report = site.check(&items).await;
    assert_eq!(report.problems.len(), 1, "{:?}", report.problems);
    assert!(report.problems[0].starts_with("accounts:"));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn roles_that_need_two_factor_are_moved_and_must_exist(db: PgPool) {
    let site = Site::new(db).await;
    let mut items = site.items().await;
    items.insert(
        "accounts".into(),
        json!({ "registration": "admins_only", "two_factor_roles": ["authenticated"], "fields": [] }),
    );
    site.import(&items).await;
    let settings = site.content.account_settings().await.unwrap();
    assert_eq!(settings.two_factor_roles, ["authenticated"]);

    // A site without SECRET_KEY cannot take on a rule that nobody could follow,
    // but one that has it already keeps it.
    let report = site.check_with_key(&items, false).await;
    assert!(report.problems.is_empty(), "{:?}", report.problems);
    items.insert(
        "accounts".into(),
        json!({ "registration": "admins_only", "two_factor_roles": ["authenticated", "administrator"], "fields": [] }),
    );
    let report = site.check_with_key(&items, false).await;
    assert_eq!(report.problems.len(), 1, "{:?}", report.problems);
    assert!(report.problems[0].contains("SECRET_KEY"));
    assert!(site.check_with_key(&items, true).await.problems.is_empty());

    items.insert(
        "accounts".into(),
        json!({ "registration": "admins_only", "two_factor_roles": ["ghost"], "fields": [] }),
    );
    let report = site.check(&items).await;
    assert_eq!(report.problems.len(), 1, "{:?}", report.problems);
    assert!(report.problems[0].contains("ghost"));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn profile_fields_of_every_allowed_type_survive_export_and_import(db: PgPool) {
    let site = Site::new(db).await;
    let mut items = site.items().await;
    let accounts = json!({ "registration": "visitors", "fields": [
        { "name": "born", "label": "Born", "field_type": "date" },
        { "name": "seen", "label": "Seen", "field_type": "date_time" },
        { "name": "site", "label": "Site", "field_type": "link", "multiple": true },
        { "name": "colour", "label": "Colour", "field_type": "list",
            "options": [{ "key": "red", "label": "Red" }] },
        { "name": "contact", "label": "Contact", "field_type": "email", "required": true },
        { "name": "height", "label": "Height", "field_type": "decimal" },
        { "name": "pick", "label": "Pick", "field_type": "content", "content_types": ["page"] },
    ] });
    items.insert("accounts".into(), accounts.clone());
    site.import(&items).await;
    // What was saved is what comes out again, with nothing lost or added.
    let exported = site.items().await;
    assert_eq!(exported["accounts"], accounts);
    assert!(!site.check(&exported).await.has_changes());

    // A content reference to a type that the file does not have is refused.
    let mut broken = exported.clone();
    broken.insert(
        "accounts".into(),
        json!({ "registration": "visitors", "fields": [
            { "name": "pick", "label": "Pick", "field_type": "content", "content_types": ["nothing"] },
        ] }),
    );
    let report = site.check(&broken).await;
    assert_eq!(report.problems.len(), 1, "{:?}", report.problems);
    assert!(report.problems[0].starts_with("accounts:"));
    // A list without options is refused too.
    broken.insert(
        "accounts".into(),
        json!({ "registration": "visitors", "fields": [
            { "name": "colour", "label": "Colour", "field_type": "list" },
        ] }),
    );
    assert_eq!(site.check(&broken).await.problems.len(), 1);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn files_without_account_settings_mean_the_defaults(db: PgPool) {
    let site = Site::new(db).await;
    let current = site.content.account_settings().await.unwrap();
    let open = rustpal_entity::AccountSettings {
        registration: rustpal_entity::Registration::Visitors,
        fields: vec![],
        ..Default::default()
    };
    site.content
        .save_account_settings(&current, &open, &[])
        .await
        .unwrap();

    let mut items = site.items().await;
    items.remove("accounts");
    let report = site.check(&items).await;
    assert_eq!(names(&report.changed), ["accounts"]);
    assert!(report.deleted.is_empty());
    site.import(&items).await;
    let settings = site.content.account_settings().await.unwrap();
    assert_eq!(settings, current);

    // Even if the row is gone, the settings can be saved again.
    sqlx::query!("DELETE FROM config WHERE name = 'accounts'")
        .execute(&site.db)
        .await
        .unwrap();
    site.content
        .save_account_settings(&current, &open, &[])
        .await
        .unwrap();
    assert_eq!(site.content.account_settings().await.unwrap(), open);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn lists_and_content_references_are_checked_on_import(db: PgPool) {
    let site = Site::new(db).await;
    let field = |name: &str, field_type: &str, settings: Value| {
        let mut field = json!({ "name": name, "label": name, "field_type": field_type });
        field
            .as_object_mut()
            .unwrap()
            .extend(settings.as_object().unwrap().clone());
        field
    };
    let kind = |fields: Vec<Value>| json!({ "id": "event", "label": "Event", "moderated": false, "fields": fields });
    let mut items = site.items().await;
    items.insert(
        "content_type.event".into(),
        kind(vec![
            field("size", "list", json!({ "options": [] })),
            field(
                "again",
                "list",
                json!({ "options": [
                { "key": "a", "label": "A" }, { "key": "a", "label": "B" }
            ] }),
            ),
            field(
                "related",
                "content",
                json!({ "content_types": ["missing"] }),
            ),
        ]),
    );
    let report = site.check(&items).await;
    assert_eq!(report.problems.len(), 3, "{:?}", report.problems);

    // A type may refer to itself and to the other types of the site.
    items.insert(
        "content_type.event".into(),
        kind(vec![
            field(
                "size",
                "list",
                json!({ "options": [{ "key": "a", "label": "A" }] }),
            ),
            field(
                "related",
                "content",
                json!({ "content_types": ["event", "page"] }),
            ),
        ]),
    );
    let report = site.import(&items).await;
    assert!(report.problems.is_empty(), "{:?}", report.problems);
    let event = site.content.content_type("event").await.unwrap();
    assert_eq!(event.fields[0].options.len(), 1);
    assert_eq!(event.fields[1].content_types, ["event", "page"]);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn limits_cannot_name_a_type_that_the_same_import_deletes(db: PgPool) {
    let site = Site::new(db).await;
    let mut items = site.items().await;
    let kind = json!({ "id": "article", "label": "Article", "moderated": false, "fields": [
        { "name": "related", "label": "Related", "field_type": "content",
          "content_types": ["page"] },
    ] });
    items.insert("content_type.article".into(), kind);
    // `page` is in the files, so this is fine.
    assert!(site.check(&items).await.problems.is_empty());
    // Without `page` in the files, the import deletes it.
    items.remove("content_type.page");
    let report = site.check(&items).await;
    assert_eq!(report.problems.len(), 1, "{:?}", report.problems);
    assert!(report.problems[0].contains("Choose content types that exist."));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn image_styles_move_between_sites(db: PgPool) {
    let site = Site::new(db).await;
    let mut items = site.items().await;
    for style in ["thumbnail", "medium", "large", "wide"] {
        assert!(
            items.contains_key(&format!("image_style.{style}")),
            "{style}"
        );
    }
    let banner =
        json!({ "id": "banner", "label": "Banner", "width": 1200, "height": 300, "crop": true });
    items.insert("image_style.banner".into(), banner);
    items.get_mut("image_style.medium").unwrap()["width"] = json!(500);
    items.remove("image_style.wide");

    let report = site.check(&items).await;
    assert_eq!(names(&report.added), ["image_style.banner"]);
    assert_eq!(names(&report.changed), ["image_style.medium"]);
    assert_eq!(names(&report.deleted), ["image_style.wide"]);
    site.import(&items).await;
    assert_eq!(site.items().await, items);
    assert!(!site.check(&items).await.has_changes());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn wrong_image_styles_are_not_imported(db: PgPool) {
    let site = Site::new(db).await;
    let items = site.items().await;
    // Nothing is wrong yet.
    assert!(site.check(&items).await.problems.is_empty());
    let wrong = |change: &dyn Fn(&mut Items)| {
        let mut items = items.clone();
        change(&mut items);
        items
    };
    let cases = [
        wrong(&|items| items.get_mut("image_style.medium").unwrap()["width"] = json!(3)),
        wrong(&|items| items.get_mut("image_style.medium").unwrap()["crop"] = json!(true)),
        wrong(&|items| items.get_mut("image_style.medium").unwrap()["id"] = json!("other")),
        // A field that uses a style that is not there.
        wrong(&|items| {
            let field = json!({
                "name": "photo", "label": "Photo", "field_type": "media", "image_style": "banner"
            });
            items.get_mut("content_type.page").unwrap()["fields"]
                .as_array_mut()
                .unwrap()
                .push(field);
        }),
    ];
    for items in cases {
        let report = site.check(&items).await;
        assert!(!report.problems.is_empty());
        assert!(site.items().await != items);
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn exports_from_before_workflows_still_import(db: PgPool) {
    let site = Site::new(db).await;
    let mut items = site.items().await;
    // An old export has no workflows, and `moderated` instead of a workflow.
    items.retain(|name, _| !name.starts_with("workflow."));
    items.insert(
        "content_type.page".into(),
        json!({ "id": "page", "label": "Page", "moderated": true, "fields": [] }),
    );
    let report = site.import(&items).await;
    assert!(report.deleted.is_empty(), "{report}");
    let page = site.content.content_type("page").await.unwrap();
    assert_eq!(page.workflow.as_deref(), Some("editorial"));
    // Importing it again is not a change.
    assert!(!site.check(&items).await.has_changes());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn workflows_are_exported_and_checked_on_import(db: PgPool) {
    let site = Site::new(db).await;
    let items = site.items().await;
    assert!(items.contains_key("workflow.editorial"));

    let legal = json!({
        "id": "legal", "label": "Legal", "initial": "draft",
        "states": [
            { "id": "draft", "label": "Draft", "published": false, "live": false },
            { "id": "published", "label": "Published", "published": true, "live": true },
        ],
        "transitions": [
            { "id": "publish", "label": "Publish", "from": ["draft"], "to": "published" },
            { "id": "create_draft", "label": "Save as draft", "from": ["draft", "published"],
              "to": "draft" },
        ],
    });
    let mut changed = items.clone();
    changed.insert("workflow.legal".into(), legal.clone());
    changed.insert(
        "content_type.page".into(),
        json!({ "id": "page", "label": "Page", "workflow": "legal", "fields": [] }),
    );
    // Roles may use the transitions of workflows that arrive with them.
    let mut role = changed["role.authenticated"].clone();
    role["permissions"]
        .as_array_mut()
        .unwrap()
        .push(json!("use legal transition publish"));
    changed.insert("role.authenticated".into(), role);
    site.import(&changed).await;
    let page = site.content.content_type("page").await.unwrap();
    assert_eq!(page.workflow.as_deref(), Some("legal"));

    // A workflow that makes no sense, a type that names one that does not
    // exist, and a state that content is in, are all refused.
    let mut broken = changed.clone();
    broken.insert(
        "workflow.legal".into(),
        json!({ "id": "legal", "label": "", "initial": "x",
        "states": [], "transitions": [] }),
    );
    let report = site.check(&broken).await;
    assert!(
        report
            .problems
            .iter()
            .any(|problem| problem.starts_with("workflow.legal")),
        "{report}"
    );

    let mut missing = changed.clone();
    missing.insert(
        "content_type.page".into(),
        json!({ "id": "page", "label": "Page", "workflow": "nothing", "fields": [] }),
    );
    let report = site.check(&missing).await;
    assert!(
        report
            .problems
            .iter()
            .any(|problem| problem.starts_with("content_type.page")),
        "{report}"
    );

    let mut node = Node::new("page", None);
    node.title = "Terms".into();
    node.state = State::published();
    let id = site.content.save(node, None).await.unwrap();
    let mut node = site.content.load(id).await.unwrap().unwrap();
    node.state = State::draft();
    site.content.save(node, None).await.unwrap();
    let mut without = changed.clone();
    let mut small = legal;
    small["states"] = json!([
        { "id": "published", "label": "Published", "published": true, "live": true },
    ]);
    small["initial"] = json!("published");
    small["transitions"] = json!([
        { "id": "create_draft", "label": "Save", "from": ["published"], "to": "published" },
    ]);
    without.insert("workflow.legal".into(), small);
    let report = site.check(&without).await;
    assert!(
        report
            .problems
            .iter()
            .any(|problem| problem.contains("states that its workflow does not have")),
        "{report}"
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn importing_cannot_change_what_a_state_with_content_means(db: PgPool) {
    let site = Site::new(db).await;
    let page = ContentType {
        preview_url: None,
        id: "page".into(),
        label: "Page".into(),
        workflow: None,
        fields: vec![],
        ..Default::default()
    };
    let moderated = ContentType {
        workflow: Some("editorial".into()),
        ..page.clone()
    };
    site.content.update_type(&page, &moderated).await.unwrap();
    // A published page with a draft in review waiting beside it.
    let mut node = Node::new("page", None);
    node.title = "Terms".into();
    node.state = State::published();
    let id = site.content.save(node, None).await.unwrap();
    let live = site.content.load(id).await.unwrap().unwrap();
    let mut draft = site.content.latest(live).await.unwrap();
    draft.state = State::new("review");
    site.content.save(draft, None).await.unwrap();

    // An export in which a review is published, as from a site that tried it.
    let mut items = site.items().await;
    let editorial = items.get_mut("workflow.editorial").unwrap();
    editorial["states"][1]["published"] = json!(true);
    editorial["states"][1]["live"] = json!(true);
    let report = site.check(&items).await;
    assert!(
        report
            .problems
            .iter()
            .any(|problem| problem.starts_with("workflow.editorial")
                && problem.contains("1 version uses")),
        "{report}"
    );
    let confirmed = Some(&report);
    let saved = import(
        &site.db,
        &site.content,
        &site.layout,
        &site.modules,
        &items,
        confirmed,
        true,
    )
    .await
    .unwrap();
    assert!(!saved.1);
    let workflow = site.content.workflow("editorial").await.unwrap().unwrap();
    assert!(!workflow.states[1].published);
    let live = site.content.load(id).await.unwrap().unwrap();
    assert!(live.is_published());
    assert!(!live.draft.unwrap().published);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn themes_are_moved_and_old_files_without_them_are_not_a_change(db: PgPool) {
    let site = Site::new(db).await;
    let mut items = site.items().await;
    assert_eq!(items["site"]["theme"], "default");
    let settings = items.get_mut("site").unwrap().as_object_mut().unwrap();
    settings.remove("theme");
    settings.remove("admin_theme");
    assert!(!site.check(&items).await.has_changes());

    items.get_mut("site").unwrap()["theme"] = json!("fjord");
    site.import(&items).await;
    assert_eq!(site.items().await["site"]["theme"], "fjord");
    assert_eq!(site.items().await["site"]["admin_theme"], "default");
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn files_from_before_image_styles_keep_the_default_styles(db: PgPool) {
    let site = Site::new(db).await;
    let mut items = site.items().await;
    // An old export has no image styles and does not say which format it is.
    items.retain(|name, _| !name.starts_with("image_style.") && name != "export");
    let report = site.check(&items).await;
    assert!(report.deleted.is_empty(), "{report}");
    assert!(
        report
            .notes
            .iter()
            .any(|note| note.contains("image styles") && note.contains("kept"))
    );
    site.import(&items).await;
    let after = site.items().await;
    for style in ["thumbnail", "medium", "large", "wide"] {
        assert!(
            after.contains_key(&format!("image_style.{style}")),
            "{style}"
        );
    }

    // Styles that an old file does have are still applied.
    items.insert(
        "image_style.banner".into(),
        json!({ "id": "banner", "label": "Banner", "width": 1200, "height": 300, "crop": true }),
    );
    let report = site.check(&items).await;
    assert_eq!(names(&report.added), ["image_style.banner"]);
    assert!(report.deleted.is_empty());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn new_files_without_image_styles_delete_them_and_say_so(db: PgPool) {
    let site = Site::new(db).await;
    let mut items = site.items().await;
    assert!(items.contains_key("export"));
    items.retain(|name, _| !name.starts_with("image_style."));
    let report = site.check(&items).await;
    assert_eq!(report.deleted.len(), 4, "{report}");
    assert!(
        report
            .notes
            .iter()
            .any(|note| note.contains("image styles") && note.contains("deleted"))
    );
    site.import(&items).await;
    assert!(
        !site
            .items()
            .await
            .keys()
            .any(|name| name.starts_with("image_style."))
    );
    // Exporting a site without styles and importing it again is no change.
    let again = site.items().await;
    assert!(!site.check(&again).await.has_changes());
}

fn old_editor() -> Value {
    json!({
        "label": "Editor",
        "is_admin": false,
        "permissions": ["access content", "edit any page content", "publish content", "archive content"],
    })
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn files_from_before_workflows_get_the_permissions_that_the_update_gave(db: PgPool) {
    let site = Site::new(db).await;
    let mut items = site.items().await;
    items.retain(|name, _| !name.starts_with("workflow.") && name != "export");
    items.insert("role.editor".into(), old_editor());
    items.insert(
        "role.writer".into(),
        json!({ "label": "Writer", "is_admin": false, "permissions": ["create page content"] }),
    );

    let report = site.check(&items).await;
    assert!(report.problems.is_empty(), "{report}");
    assert!(
        report
            .notes
            .iter()
            .any(|note| note.contains("before workflows"))
    );
    site.import(&items).await;

    let after = site.items().await;
    let permissions = |name: &str| -> Vec<String> {
        serde_json::from_value(after[name]["permissions"].clone()).unwrap()
    };
    let editor = permissions("role.editor");
    for wanted in [
        "access content",
        "edit any page content",
        "use editorial transition publish",
        "use editorial transition archive",
        "use editorial transition create_draft",
        "use editorial transition submit",
        "use editorial transition send_back",
        "use editorial transition restore",
    ] {
        assert!(editor.iter().any(|p| p == wanted), "{wanted}: {editor:?}");
    }
    assert!(!editor.iter().any(|p| p == "publish content"));
    assert_eq!(permissions("role.writer").len(), 5);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn publishers_who_cannot_edit_may_still_send_content_back(db: PgPool) {
    let site = Site::new(db).await;
    let mut items = site.items().await;
    items.retain(|name, _| !name.starts_with("workflow.") && name != "export");
    items.insert(
        "role.publisher".into(),
        json!({ "label": "Publisher", "is_admin": false, "permissions": ["publish content"] }),
    );
    site.import(&items).await;
    let after = site.items().await;
    let mut permissions: Vec<String> =
        serde_json::from_value(after["role.publisher"]["permissions"].clone()).unwrap();
    permissions.sort();
    assert_eq!(
        permissions,
        [
            "use editorial transition create_draft",
            "use editorial transition publish",
            "use editorial transition send_back",
        ]
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_broken_export_file_is_told_apart_from_a_newer_one(db: PgPool) {
    let site = Site::new(db).await;
    let items = site.items().await;
    for broken in [
        json!({}),
        json!({ "format": -1 }),
        json!({ "format": 1.5 }),
        json!({ "format": "2" }),
        json!([2]),
    ] {
        let mut items = items.clone();
        items.insert("export".into(), broken.clone());
        let report = site.check(&items).await;
        assert!(
            report
                .problems
                .iter()
                .any(|p| p.contains("must say which format")),
            "{broken}: {report}"
        );
    }
    let mut newer = items.clone();
    newer.insert("export".into(), json!({ "format": 99 }));
    let report = site.check(&newer).await;
    assert!(report.problems.iter().any(|p| p.contains("Update Rustpal")));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn the_notes_about_image_styles_count_correctly(db: PgPool) {
    let site = Site::new(db).await;
    let mut items = site.items().await;
    for style in ["medium", "large", "wide"] {
        items.remove(&format!("image_style.{style}"));
    }
    site.import(&items).await;
    items.retain(|name, _| !name.starts_with("image_style."));
    let report = site.check(&items).await;
    assert!(
        report
            .notes
            .iter()
            .any(|n| n.contains("the site's image style will be deleted"))
    );
    items.remove("export");
    let report = site.check(&items).await;
    assert!(
        report
            .notes
            .iter()
            .any(|n| n.contains("The image style of the site that are not in it are kept (1)")),
        "{report}"
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn old_views_are_not_shown_as_changed(db: PgPool) {
    let site = Site::new(db).await;
    let mut items = site.items().await;
    let mut news = view(json!(null));
    news["filters"] = json!([]);
    items.insert("view.news".into(), news);
    site.import(&items).await;
    let mut old = site.items().await;
    let view = old.get_mut("view.news").unwrap().as_object_mut().unwrap();
    view.remove("display");
    view.remove("group_by");
    assert!(!site.check(&old).await.has_changes());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn files_from_before_account_settings_and_themes_keep_the_sites(db: PgPool) {
    let site = Site::new(db).await;
    let current = site.content.account_settings().await.unwrap();
    let open = rustpal_entity::AccountSettings {
        registration: rustpal_entity::Registration::Visitors,
        fields: vec![],
        ..Default::default()
    };
    site.content
        .save_account_settings(&current, &open, &[])
        .await
        .unwrap();
    let mut items = site.items().await;
    items.get_mut("site").unwrap()["theme"] = json!("fjord");
    items.get_mut("site").unwrap()["admin_theme"] = json!("fjord");
    site.import(&items).await;

    let mut old = site.items().await;
    old.remove("export");
    old.remove("accounts");
    let settings = old.get_mut("site").unwrap().as_object_mut().unwrap();
    settings.remove("theme");
    settings.remove("admin_theme");
    let report = site.check(&old).await;
    assert!(!report.has_changes(), "{report}");
    assert!(report.notes.iter().any(|n| n.contains("account settings")));
    assert!(report.notes.iter().any(|n| n.contains("fjord")));
    site.import(&old).await;
    assert_eq!(site.content.account_settings().await.unwrap(), open);
    assert_eq!(site.items().await["site"]["theme"], "fjord");
    assert_eq!(site.items().await["site"]["admin_theme"], "fjord");

    // A new file that has a theme sets it, even if it is the default.
    let mut new = site.items().await;
    new.get_mut("site").unwrap()["theme"] = json!("default");
    assert_eq!(names(&site.check(&new).await.changed), ["site"]);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_site_without_workflows_imports_its_own_export(db: PgPool) {
    let site = Site::new(db).await;
    let mut items = site.items().await;
    items.retain(|name, _| !name.starts_with("workflow."));
    items.insert(
        "role.writer".into(),
        json!({ "label": "Writer", "is_admin": false, "permissions": ["edit any page content"] }),
    );
    site.import(&items).await;
    // The site keeps its workflow when the file has none, so remove it here.
    sqlx::query!("DELETE FROM config WHERE name LIKE 'workflow.%'")
        .execute(&site.db)
        .await
        .unwrap();
    let exported = site.items().await;
    assert_eq!(exported["export"]["format"], 2);
    assert!(!exported.keys().any(|name| name.starts_with("workflow.")));
    let report = site.check(&exported).await;
    assert!(report.problems.is_empty(), "{report}");
    assert!(!report.has_changes(), "{report}");
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn old_files_need_the_editorial_workflow_to_get_its_permissions(db: PgPool) {
    let site = Site::new(db).await;
    let mut items = site.items().await;
    items.retain(|name, _| !name.starts_with("workflow.") && name != "export");
    items.insert("role.editor".into(), old_editor());
    sqlx::query!("DELETE FROM config WHERE name LIKE 'workflow.%'")
        .execute(&site.db)
        .await
        .unwrap();
    let report = site.check(&items).await;
    assert!(
        report
            .problems
            .iter()
            .any(|p| p.contains("no editorial workflow")),
        "{report}"
    );
    assert!(!report.problems.iter().any(|p| p.contains("does not exist")));

    // Roles that already use the new names are not changed, and need nothing.
    let mut current = site.items().await;
    current.remove("export");
    let report = site.check(&current).await;
    assert!(report.problems.is_empty(), "{report}");
    assert!(!report.notes.iter().any(|n| n.contains("before workflows")));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_view_cannot_be_imported_at_the_path_of_a_page_of_a_module(db: PgPool) {
    let site = Site::with_pages(db, vec!["/news/{id}"]).await;
    assert!(site.content.reserved_paths.is_empty());
    let mut items = site.items().await;
    let rust = json!({ "vocabulary": "tags", "name": "Rust" });
    let mut hidden = view(rust);
    hidden["path"] = json!("/news/latest");
    items.insert("view.news".into(), hidden);

    let report = site.check(&items).await;
    assert!(
        report
            .problems
            .iter()
            .any(|problem| problem == "view.news: This path is used by the site itself."),
        "{:?}",
        report.problems
    );
    let (_, saved) = import(
        &site.db,
        &site.content,
        &site.layout,
        &site.modules,
        &items,
        Some(&report),
        true,
    )
    .await
    .unwrap();
    assert!(!saved);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn path_patterns_and_search_settings_move_between_sites(db: PgPool) {
    let site = Site::new(db).await;
    let mut items = site.items().await;
    // A file from before patterns has neither, and imports without a change.
    assert!(!site.check(&items).await.has_changes());
    items.insert(
        "content_type.page".into(),
        json!({ "id": "page", "label": "Page", "fields": [
            { "name": "summary", "label": "Summary", "field_type": "long_text",
              "required": false, "multiple": false, "vocabulary": null }
        ], "path_pattern": "/pages/[year]/[title]",
        "seo": { "description_field": "summary", "in_sitemap": false } }),
    );
    site.import(&items).await;
    let page = site.content.content_type("page").await.unwrap();
    assert_eq!(page.path_pattern.as_deref(), Some("/pages/[year]/[title]"));
    assert_eq!(page.seo.description_field.as_deref(), Some("summary"));
    assert!(!page.seo.in_sitemap);
    assert_eq!(site.items().await, items);

    let mut wrong = items.clone();
    wrong.get_mut("content_type.page").unwrap()["path_pattern"] = json!("/[field:missing]");
    let report = site.check(&wrong).await;
    assert_eq!(report.problems.len(), 1, "{report}");
    assert!(
        report.problems[0].starts_with("content_type.page"),
        "{report}"
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_role_with_an_unknown_permission_is_reported_by_name(db: PgPool) {
    let site = Site::new(db).await;
    let mut items = site.items().await;
    items.insert(
        "role.writer".into(),
        json!({
            "id": "writer",
            "label": "Writer",
            "is_admin": false,
            "permissions": ["fly to the moon"],
        }),
    );
    let report = site.check(&items).await;
    assert!(
        report
            .problems
            .iter()
            .any(|problem| problem
                == "role.writer: The permission “fly to the moon” does not exist."),
        "{:?}",
        report.problems
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn the_site_settings_and_blocks_of_a_file_are_checked_like_the_forms(db: PgPool) {
    let mut site = Site::new(db).await;
    site.layout = site.layout.clone().with_themes(vec!["default".into()]);
    let mut items = site.items().await;
    let mut settings = items["site"].clone();
    settings["theme"] = json!("nonexistent");
    items.insert("site".into(), settings);
    let block = json!({
        "title": "",
        "region": "sidebar",
        "block_type": "text",
        "settings": { "text": "<p>Hi</p>" },
        "show": { "paths": [], "content_types": ["nothing"], "roles": ["nobody"] },
    });
    items.insert("blocks".into(), json!([block]));
    let report = site.check(&items).await;
    for problem in [
        "site: Choose a theme.",
        "blocks: Choose content types that exist.",
        "blocks: Choose roles that exist.",
    ] {
        assert!(
            report.problems.iter().any(|found| found == problem),
            "{problem}: {:?}",
            report.problems
        );
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn importing_cannot_change_the_type_of_a_saved_profile_field(db: PgPool) {
    let site = Site::new(db).await;
    let mut items = site.items().await;
    let with = |field_type: &str| {
        json!({ "registration": "visitors", "fields": [
            { "name": "age", "label": "Age", "field_type": field_type },
        ] })
    };
    items.insert("accounts".into(), with("text"));
    site.import(&items).await;
    items.insert("accounts".into(), with("integer"));
    let report = site.check(&items).await;
    assert_eq!(report.problems.len(), 1, "{:?}", report.problems);
    assert!(report.problems[0].starts_with("accounts:"));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn importing_without_a_profile_field_says_how_many_answers_go_and_deletes_them(db: PgPool) {
    let site = Site::new(db.clone()).await;
    let mut items = site.items().await;
    items.insert(
        "accounts".into(),
        json!({ "registration": "visitors", "fields": [
            { "name": "bio", "label": "Bio", "field_type": "text" },
        ] }),
    );
    site.import(&items).await;
    let ann = rustpal_auth::User::create(&db, "ann", "correct horse", &[])
        .await
        .unwrap();
    let values = json!({ "bio": [{ "type": "text", "value": "Hello" }] });
    rustpal_auth::User::set_fields(&db, ann, &values)
        .await
        .unwrap();

    items.insert(
        "accounts".into(),
        json!({ "registration": "visitors", "fields": [] }),
    );
    let report = site.check(&items).await;
    assert!(
        report
            .notes
            .iter()
            .any(|note| note.contains("1 person") && note.contains("Bio")),
        "{:?}",
        report.notes
    );
    site.import(&items).await;
    assert!(site.content.profile_answers().await.unwrap().is_empty());
    let (_, fields) = rustpal_auth::User::profile(&db, ann).await.unwrap();
    assert_eq!(fields, json!({}));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn the_search_language_and_exposed_filters_move_between_sites(db: PgPool) {
    let site = Site::new(db).await;
    let mut items = site.items().await;
    assert_eq!(items["site"]["search_language"], "simple");
    items.get_mut("site").unwrap()["search_language"] = json!("german");
    site.import(&items).await;
    assert_eq!(site.items().await["site"]["search_language"], "german");

    // A file from before search leaves the language alone.
    let mut old = site.items().await;
    old.get_mut("site")
        .unwrap()
        .as_object_mut()
        .unwrap()
        .remove("search_language");
    assert!(!site.check(&old).await.has_changes());
    site.import(&old).await;
    assert_eq!(site.items().await["site"]["search_language"], "german");

    // A language that does not exist is refused.
    items.get_mut("site").unwrap()["search_language"] = json!("klingon");
    assert!(!site.check(&items).await.problems.is_empty());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_preview_address_travels_with_the_content_type_and_is_checked(db: PgPool) {
    let site = Site::new(db).await;
    let mut items = site.items().await;
    let mut page = json!({ "id": "page", "label": "Page", "fields": [] });
    page["preview_url"] = json!("javascript:alert({token})");
    items.insert("content_type.page".into(), page.clone());
    let report = site.check(&items).await;
    assert!(
        report
            .problems
            .iter()
            .any(|problem| problem.starts_with("content_type.page: Start with https://")),
        "{report}"
    );
    page["preview_url"] = json!("https://www.example.com/preview?t={token}");
    items.insert("content_type.page".into(), page);
    site.import(&items).await;
    let saved = site.content.content_type("page").await.unwrap();
    assert_eq!(
        saved.preview_url.as_deref(),
        Some("https://www.example.com/preview?t={token}")
    );
    // Exported again, it is the same, and old files without it still work.
    assert_eq!(
        site.items().await["content_type.page"]["preview_url"],
        "https://www.example.com/preview?t={token}"
    );
    assert!(!site.check(&items).await.has_changes());
}
