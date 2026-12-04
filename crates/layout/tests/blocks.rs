#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use object_store::memory::InMemory;
use rustpal_auth::{Account, PermissionRegistry, Role, RoleId, Roles, UserId};
use rustpal_entity::{ACCESS_CONTENT, Content, Error, permissions};
use rustpal_layout::{Block, Layout, Region, Viewer, Visibility};
use rustpal_media::MediaLibrary;
use rustpal_views::Views;
use serde_json::{Value, json};
use sqlx::PgPool;

fn layout(db: &PgPool) -> Layout {
    let content = Arc::new(Content::new(db.clone()).unwrap());
    let views = Views::new(db.clone(), content.clone());
    let media = MediaLibrary::new(db.clone(), Arc::new(InMemory::new()));
    Layout::new(db.clone(), content, views, media).unwrap()
}

fn text(title: &str, show: Visibility) -> Block {
    Block {
        title: title.into(),
        region: Region::Footer,
        block_type: "text".into(),
        settings: json!({ "text": "<p>Hi</p>" }),
        show,
    }
}

async fn titles(layout: &Layout, path: &str, account: &Account) -> Vec<String> {
    let mut defined = PermissionRegistry::default();
    for permission in permissions(&[], &[]) {
        defined.register(permission).unwrap();
    }
    let mut roles = Roles::default();
    roles
        .add(Role::new(RoleId::new("editor").unwrap(), "Editor"))
        .unwrap();
    roles
        .grant(&RoleId::anonymous(), &ACCESS_CONTENT, &defined)
        .unwrap();
    let permissions = roles.permissions_for(account);
    let viewer = Viewer {
        account,
        permissions: &permissions,
    };
    let (blocks, _) = layout.build_blocks(path, viewer).await.unwrap();
    blocks.into_iter().map(|block| block.title).collect()
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn blocks_appear_where_they_should(db: PgPool) {
    let layout = layout(&db);
    let strings = |items: &[&str]| items.iter().map(|item| (*item).to_owned()).collect();
    let blocks = vec![
        text("everywhere", Visibility::default()),
        text(
            "news",
            Visibility {
                paths: strings(&["/about", "/news/*"]),
                ..Default::default()
            },
        ),
        text(
            "editors",
            Visibility {
                roles: strings(&["editor"]),
                ..Default::default()
            },
        ),
    ];
    let original = layout.blocks().await.unwrap();
    layout.save_blocks(&original, blocks).await.unwrap();

    let anonymous = Account::anonymous();
    let editor = Account::user(UserId(1), [RoleId::new("editor").unwrap()]);
    assert_eq!(titles(&layout, "/", &anonymous).await, ["everywhere"]);
    assert_eq!(
        titles(&layout, "/", &editor).await,
        ["everywhere", "editors"]
    );
    for (path, shown) in [
        ("/about", true),
        ("/news/one", true),
        ("/news", false),
        ("/newsletter", false),
    ] {
        let titles = titles(&layout, path, &anonymous).await;
        assert_eq!(titles.contains(&"news".to_owned()), shown, "{path}");
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn settings_are_checked_and_cleaned(db: PgPool) {
    let layout = layout(&db);
    let original = layout.blocks().await.unwrap();
    let block = |block_type: &str, settings: Value| Block {
        block_type: block_type.into(),
        settings,
        ..text("", Visibility::default())
    };
    let wrong = vec![
        block("missing", json!({})),
        block("menu", json!({ "menu": "missing" })),
        block("view", json!({ "view": "missing", "limit": 5 })),
        block("text", json!({ "text": "<p></p>" })),
        block("text", json!({})),
        text(
            "",
            Visibility {
                paths: vec!["about".into()],
                ..Default::default()
            },
        ),
    ];
    let result = layout.save_blocks(&original, wrong).await;
    let Err(Error::Invalid(errors)) = result else {
        panic!()
    };
    assert_eq!(errors.len(), 6, "{errors:?}");

    let unsafe_text = json!({ "text": "<p>Hi<script>alert(1)</script></p>" });
    layout
        .save_blocks(&original, vec![block("text", unsafe_text)])
        .await
        .unwrap();
    assert_eq!(
        layout.blocks().await.unwrap()[0].settings,
        json!({ "text": "<p>Hi</p>" })
    );
    assert!(matches!(
        layout.save_blocks(&original, vec![]).await,
        Err(Error::Conflict)
    ));
}
