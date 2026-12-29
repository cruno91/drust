#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use object_store::memory::InMemory;
use rustpal_auth::{Account, PermissionRegistry, RoleId, Roles};
use rustpal_cache::{Cache, Snapshot};
use rustpal_core::EntityId;
use rustpal_entity::{ACCESS_CONTENT, Content, ContentType, Error, Node, State, permissions};
use rustpal_layout::{Layout, LinkTarget, Menu, MenuLink, Viewer};
use rustpal_media::MediaLibrary;
use rustpal_views::Views;
use sqlx::PgPool;

struct Site {
    content: Arc<Content>,
    layout: Layout,
    roles: Roles,
}

impl Site {
    async fn new(db: &PgPool) -> Self {
        let content = Arc::new(Content::new(db.clone()).unwrap());
        let page = ContentType {
            preview_url: None,
            workflow: None,
            id: "page".into(),
            label: "Page".into(),
            fields: vec![],
            ..Default::default()
        };
        content.create_type(&page).await.unwrap();
        let mut defined = PermissionRegistry::default();
        for permission in permissions(&[], &[]) {
            defined.register(permission).unwrap();
        }
        let mut roles = Roles::default();
        roles
            .grant(&RoleId::anonymous(), &ACCESS_CONTENT, &defined)
            .unwrap();
        let views = Views::new(db.clone(), content.clone());
        let media = MediaLibrary::new(db.clone(), Arc::new(InMemory::new()));
        Self {
            layout: Layout::new(db.clone(), content.clone(), views, media).unwrap(),
            content,
            roles,
        }
    }

    async fn page(&self, title: &str, published: bool) -> EntityId {
        let mut node = Node::new("page", None);
        node.title = title.into();
        node.state = if published {
            State::published()
        } else {
            State::draft()
        };
        self.content.save(node, None).await.unwrap()
    }

    /// The links an anonymous visitor sees, as `label url`, with children after
    /// their parent.
    async fn links(&self, menu: &str) -> Vec<String> {
        let account = Account::anonymous();
        let permissions = self.roles.permissions_for(&account);
        let viewer = Viewer {
            account: &account,
            permissions: &permissions,
        };
        let (links, _) = self.layout.menu_links(menu, viewer).await.unwrap();
        let all = links
            .iter()
            .flat_map(|link| [link].into_iter().chain(&link.children));
        all.map(|link| format!("{} {}", link.label, link.url))
            .collect()
    }
}

fn link(label: &str, target: LinkTarget, children: Vec<MenuLink>) -> MenuLink {
    MenuLink {
        label: label.into(),
        target,
        children,
    }
}

fn menu(links: Vec<MenuLink>) -> Menu {
    Menu {
        id: "footer".into(),
        label: "Footer".into(),
        links,
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn visitors_see_only_links_they_can_follow(db: PgPool) {
    let site = Site::new(&db).await;
    let public = site.page("Public", true).await;
    let draft = site.page("Draft", false).await;
    let home = || LinkTarget::Url("/".into());
    let links = vec![
        link(
            "Public",
            LinkTarget::Node(public),
            vec![link("Draft", LinkTarget::Node(draft), vec![])],
        ),
        link(
            "Draft",
            LinkTarget::Node(draft),
            vec![link("Hidden", home(), vec![])],
        ),
        link("Home", home(), vec![]),
    ];
    site.layout.save_menu(None, &menu(links)).await.unwrap();
    let expected = [format!("Public /node/{public}"), "Home /".to_owned()];
    assert_eq!(site.links("footer").await, expected);
    assert!(site.links("missing").await.is_empty());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn links_follow_content_that_moves(db: PgPool) {
    let site = Site::new(&db).await;
    let id = site.page("About", true).await;
    let about = link("About", LinkTarget::Node(id), vec![]);
    site.layout
        .save_menu(None, &menu(vec![about]))
        .await
        .unwrap();

    let account = Account::anonymous();
    let permissions = site.roles.permissions_for(&account);
    let viewer = Viewer {
        account: &account,
        permissions: &permissions,
    };
    let cache = Cache::new(db.clone(), 10);
    let snapshot = Snapshot::take(&db).await.unwrap();
    let (_, depends_on) = site.layout.menu_links("footer", viewer).await.unwrap();
    cache.set("page".into(), (), &depends_on, snapshot);

    let mut node = site.content.load(id).await.unwrap().unwrap();
    node.alias = Some("/about".into());
    site.content.save(node, None).await.unwrap();
    assert!(cache.get("page").await.unwrap().is_none());
    assert_eq!(site.links("footer").await, ["About /about"]);
    let node = site.content.load(id).await.unwrap().unwrap();
    site.content.delete(&node).await.unwrap();
    assert!(site.links("footer").await.is_empty());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn mistakes_are_reported_by_link(db: PgPool) {
    let site = Site::new(&db).await;
    let url = |url: &str| LinkTarget::Url(url.into());
    let deep = link("c", url("/"), vec![link("d", url("/"), vec![])]);
    let wrong = menu(vec![
        link("", url("javascript:alert(1)"), vec![]),
        link(
            "a",
            url("/"),
            vec![link("b", LinkTarget::Node(EntityId(99)), vec![]), deep],
        ),
    ]);
    let Err(Error::Invalid(errors)) = site.layout.save_menu(None, &wrong).await else {
        panic!()
    };
    let fields: Vec<_> = errors.keys().map(String::as_str).collect();
    assert_eq!(
        fields,
        [
            "form",
            "links.0.label",
            "links.0.target",
            "links.1.children.0.target"
        ]
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn sites_start_with_a_main_menu(db: PgPool) {
    let site = Site::new(&db).await;
    assert_eq!(site.links("main").await, ["Home /"]);
    let main = site.layout.menu("main").await.unwrap();
    site.layout.save_menu(Some(&main), &main).await.unwrap();
}
