#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;

use rustpal_auth::{
    Account, AccountPermissions, PermissionId, PermissionRegistry, Role, RoleId, Roles, UserId,
};
use rustpal_core::{EntityId, FieldValue, LinkValue};
use rustpal_entity::{
    AccountSettings, Content, ContentType, Error, FieldDefinition, ListOption, Node, Registration,
    State, permissions,
};
use sqlx::PgPool;

fn field(name: &str, field_type: &str, required: bool) -> FieldDefinition {
    FieldDefinition {
        name: name.into(),
        label: name.into(),
        field_type: field_type.into(),
        required,
        ..Default::default()
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn new_sites_only_let_administrators_add_people(db: PgPool) {
    let content = Content::new(db).unwrap();
    let settings = content.account_settings().await.unwrap();
    assert_eq!(settings.registration, Registration::AdminsOnly);
    assert!(settings.fields.is_empty());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn settings_are_saved_and_changes_to_old_versions_are_refused(db: PgPool) {
    let content = Content::new(db).unwrap();
    let original = content.account_settings().await.unwrap();
    let changed = AccountSettings {
        registration: Registration::VisitorsWithApproval,
        fields: vec![field("bio", "long_text", false)],
        ..Default::default()
    };
    content
        .save_account_settings(&original, &changed, &[])
        .await
        .unwrap();
    assert_eq!(content.account_settings().await.unwrap(), changed);
    let result = content
        .save_account_settings(&original, &changed, &[])
        .await;
    assert!(matches!(result, Err(Error::Conflict)));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn only_simple_field_types_are_allowed_for_profiles(db: PgPool) {
    let content = Content::new(db).unwrap();
    let original = content.account_settings().await.unwrap();
    let changed = AccountSettings {
        registration: Registration::Visitors,
        fields: vec![
            field("bio", "text", false),
            field("photo", "media", false),
            field("bio", "boolean", false),
        ],
        ..Default::default()
    };
    let Err(Error::Invalid(errors)) = content
        .save_account_settings(&original, &changed, &[])
        .await
    else {
        panic!("saved");
    };
    assert!(errors.contains_key("fields.1.field_type"));
    assert!(errors.contains_key("fields.2.name"));
    assert_eq!(content.account_settings().await.unwrap(), original);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn profile_values_are_checked_against_the_fields(db: PgPool) {
    let content = Content::new(db).unwrap();
    let settings = AccountSettings {
        registration: Registration::Visitors,
        fields: vec![field("bio", "text", true), field("age", "integer", false)],
        ..Default::default()
    };
    let profile = settings.profile_type();
    let mut values = BTreeMap::new();
    let errors = profile.check_fields(&values, &content.field_types, None);
    assert_eq!(errors.keys().collect::<Vec<_>>(), ["fields.bio"]);

    values.insert("bio".to_owned(), vec![FieldValue::Text("Hi".into())]);
    values.insert("age".to_owned(), vec![FieldValue::Text("old".into())]);
    values.insert("other".to_owned(), vec![FieldValue::Text("x".into())]);
    let errors = profile.check_fields(&values, &content.field_types, None);
    assert_eq!(
        errors.keys().collect::<Vec<_>>(),
        ["fields.age", "fields.other"]
    );
}

/// Saves settings with one profile field of this type, and returns what they
/// are checked against.
async fn profile_with(db: &PgPool, field: FieldDefinition) -> (Content, AccountSettings) {
    let content = Content::new(db.clone()).unwrap();
    let original = content.account_settings().await.unwrap();
    let changed = AccountSettings {
        registration: Registration::Visitors,
        fields: vec![field],
        ..Default::default()
    };
    content
        .save_account_settings(&original, &changed, &[])
        .await
        .unwrap();
    let settings = content.account_settings().await.unwrap();
    (content, settings)
}

/// The errors of a profile whose only field holds `values`.
async fn errors_of(
    content: &Content,
    settings: &AccountSettings,
    values: Vec<FieldValue>,
) -> Vec<String> {
    let name = settings.fields[0].name.clone();
    let fields = BTreeMap::from([(name, values)]);
    let errors = content
        .profile_errors(
            settings,
            &fields,
            &BTreeMap::new(),
            &Account::user(UserId(1), []),
            &Roles::default().permissions_for(&Account::user(UserId(1), [])),
        )
        .await
        .unwrap();
    errors.into_keys().collect()
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_profile_can_have_a_date(db: PgPool) {
    let (content, settings) = profile_with(&db, field("born", "date", false)).await;
    assert!(
        errors_of(
            &content,
            &settings,
            vec![FieldValue::Date("2026-02-28".into())]
        )
        .await
        .is_empty()
    );
    for bad in ["2026-02-30", "tomorrow", "28/02/2026"] {
        let errors = errors_of(&content, &settings, vec![FieldValue::Date(bad.into())]).await;
        assert_eq!(errors, ["fields.born"], "{bad}");
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_profile_can_have_a_date_and_time(db: PgPool) {
    let (content, settings) = profile_with(&db, field("seen", "date_time", false)).await;
    let good = FieldValue::DateTime("2026-02-28T12:30:00Z".into());
    assert!(errors_of(&content, &settings, vec![good]).await.is_empty());
    let bad = FieldValue::DateTime("2026-02-28 12:30".into());
    assert_eq!(
        errors_of(&content, &settings, vec![bad]).await,
        ["fields.seen"]
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_profile_can_have_a_link_but_not_a_script(db: PgPool) {
    let (content, settings) = profile_with(&db, field("site", "link", false)).await;
    let link = |url: &str| {
        FieldValue::Link(LinkValue {
            url: url.into(),
            title: "Mine".into(),
        })
    };
    assert!(
        errors_of(&content, &settings, vec![link("https://example.com/me")])
            .await
            .is_empty()
    );
    for bad in ["javascript:alert(1)", "not a url"] {
        assert_eq!(
            errors_of(&content, &settings, vec![link(bad)]).await,
            ["fields.site"],
            "{bad}"
        );
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_profile_can_have_a_list_of_options(db: PgPool) {
    let mut colour = field("colour", "list", false);
    colour.options = vec![
        ListOption {
            key: "red".into(),
            label: "Red".into(),
        },
        ListOption {
            key: "blue".into(),
            label: "Blue".into(),
        },
    ];
    let (content, settings) = profile_with(&db, colour).await;
    assert_eq!(settings.fields[0].options.len(), 2);
    let text = |text: &str| vec![FieldValue::Text(text.into())];
    assert!(errors_of(&content, &settings, text("red")).await.is_empty());
    assert_eq!(
        errors_of(&content, &settings, text("green")).await,
        ["fields.colour"]
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_list_in_a_profile_needs_options(db: PgPool) {
    let content = Content::new(db).unwrap();
    let original = content.account_settings().await.unwrap();
    let changed = AccountSettings {
        registration: Registration::Visitors,
        fields: vec![field("colour", "list", false)],
        ..Default::default()
    };
    let Err(Error::Invalid(errors)) = content
        .save_account_settings(&original, &changed, &[])
        .await
    else {
        panic!("saved");
    };
    assert!(errors.contains_key("fields.0.options"));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_profile_can_have_an_email_address(db: PgPool) {
    let (content, settings) = profile_with(&db, field("contact", "email", false)).await;
    let text = |text: &str| vec![FieldValue::Text(text.into())];
    assert!(
        errors_of(&content, &settings, text("ada@example.com"))
            .await
            .is_empty()
    );
    assert_eq!(
        errors_of(&content, &settings, text("ada@")).await,
        ["fields.contact"]
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_profile_can_have_a_decimal_number(db: PgPool) {
    let (content, settings) = profile_with(&db, field("height", "decimal", false)).await;
    assert!(
        errors_of(&content, &settings, vec![FieldValue::Float(1.75)])
            .await
            .is_empty()
    );
    assert!(
        errors_of(&content, &settings, vec![FieldValue::Int(2)])
            .await
            .is_empty()
    );
    let text = vec![FieldValue::Text("tall".into())];
    assert_eq!(
        errors_of(&content, &settings, text).await,
        ["fields.height"]
    );
    let infinite = vec![FieldValue::Float(f64::INFINITY)];
    assert_eq!(
        errors_of(&content, &settings, infinite).await,
        ["fields.height"]
    );
}

fn page() -> ContentType {
    ContentType {
        preview_url: None,
        id: "page".into(),
        label: "Page".into(),
        workflow: None,
        fields: vec![],
        ..Default::default()
    }
}

async fn saved_page(content: &Content, published: bool) -> EntityId {
    let mut node = Node::new("page", None);
    node.title = "Secret plans".into();
    if published {
        node.state = State::published();
        node.published = true;
    }
    content.save(node, None).await.unwrap()
}

fn viewer() -> (Account, AccountPermissions) {
    let mut defined = PermissionRegistry::default();
    for permission in permissions(&[page()], &[]) {
        defined.register(permission).unwrap();
    }
    let mut roles = Roles::default();
    let id = RoleId::new("viewer").unwrap();
    roles.add(Role::new(id.clone(), "Viewer")).unwrap();
    roles
        .grant(&id, &PermissionId::new("access content"), &defined)
        .unwrap();
    let account = Account::user(UserId(7), [id]);
    let permissions = roles.permissions_for(&account);
    (account, permissions)
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_profile_can_refer_to_content_that_its_owner_can_view(db: PgPool) {
    let content = Content::new(db.clone()).unwrap();
    content.create_type(&page()).await.unwrap();
    let mut mine = field("favourite", "content", false);
    mine.content_types = vec!["page".into()];
    let (content, settings) = profile_with(&db, mine).await;
    let (account, permissions) = viewer();
    let public = saved_page(&content, true).await;
    let hidden = saved_page(&content, false).await;
    let check = |id: EntityId, saved: Vec<FieldValue>| {
        let content = &content;
        let (settings, account, permissions) = (&settings, &account, &permissions);
        async move {
            let fields = BTreeMap::from([("favourite".to_owned(), vec![FieldValue::Ref(id)])]);
            let saved = BTreeMap::from([("favourite".to_owned(), saved)]);
            content
                .profile_errors(settings, &fields, &saved, account, permissions)
                .await
                .unwrap()
        }
    };
    assert!(check(public, vec![]).await.is_empty());
    // Content that exists but cannot be viewed gets the same answer as content
    // that does not exist, so that saving does not show what exists.
    let refused = check(hidden, vec![]).await;
    assert_eq!(
        refused["fields.favourite"],
        "Choose content that you can view."
    );
    // A reference that was already there stays, whoever put it there.
    assert!(
        check(hidden, vec![FieldValue::Ref(hidden)])
            .await
            .is_empty()
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_profile_reference_must_exist_and_be_of_an_allowed_type(db: PgPool) {
    let content = Content::new(db.clone()).unwrap();
    content.create_type(&page()).await.unwrap();
    let other = ContentType {
        id: "news".into(),
        label: "News".into(),
        ..page()
    };
    content.create_type(&other).await.unwrap();
    let mut mine = field("favourite", "content", false);
    mine.content_types = vec!["news".into()];
    let (content, settings) = profile_with(&db, mine).await;
    let page = saved_page(&content, true).await;
    let errors = errors_of(&content, &settings, vec![FieldValue::Ref(page)]).await;
    assert_eq!(errors, ["fields.favourite"]);
    let errors = errors_of(
        &content,
        &settings,
        vec![FieldValue::Ref(EntityId(999_999))],
    )
    .await;
    assert_eq!(errors, ["fields.favourite"]);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_profile_content_reference_can_only_name_content_types_that_exist(db: PgPool) {
    let content = Content::new(db).unwrap();
    let original = content.account_settings().await.unwrap();
    let mut mine = field("favourite", "content", false);
    mine.content_types = vec!["nothing".into()];
    let changed = AccountSettings {
        registration: Registration::Visitors,
        fields: vec![mine],
        ..Default::default()
    };
    let Err(Error::Invalid(errors)) = content
        .save_account_settings(&original, &changed, &[])
        .await
    else {
        panic!("saved");
    };
    assert!(errors.contains_key("fields.0.content_types"));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_saved_profile_field_cannot_change_its_type(db: PgPool) {
    let content = Content::new(db).unwrap();
    let original = content.account_settings().await.unwrap();
    let with = |field_type: &str| AccountSettings {
        registration: Registration::AdminsOnly,
        fields: vec![field("bio", field_type, false)],
        ..Default::default()
    };
    content
        .save_account_settings(&original, &with("text"), &[])
        .await
        .unwrap();
    let saved = content.account_settings().await.unwrap();
    let Err(Error::Invalid(errors)) = content
        .save_account_settings(&saved, &with("integer"), &[])
        .await
    else {
        panic!("saved");
    };
    assert!(errors.contains_key("fields.0.field_type"));
    // The label can change, and a field can be added.
    let mut more = with("text");
    more.fields[0].label = "About you".into();
    more.fields.push(field("age", "integer", false));
    content
        .save_account_settings(&saved, &more, &[])
        .await
        .unwrap();
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn profile_reference_errors_do_not_tell_missing_hidden_and_other_types_apart(db: PgPool) {
    let content = Content::new(db.clone()).unwrap();
    content.create_type(&page()).await.unwrap();
    let other = ContentType {
        id: "news".into(),
        label: "News".into(),
        ..page()
    };
    content.create_type(&other).await.unwrap();
    let mut mine = field("favourite", "content", false);
    mine.content_types = vec!["news".into()];
    let (content, settings) = profile_with(&db, mine).await;
    let (account, permissions) = viewer();
    let hidden_page = saved_page(&content, false).await;
    let mut news = Node::new("news", None);
    news.title = "Hidden news".into();
    let hidden_news = content.save(news, None).await.unwrap();
    let mut answers = Vec::new();
    for id in [hidden_page, hidden_news, EntityId(999_999)] {
        let fields = BTreeMap::from([("favourite".to_owned(), vec![FieldValue::Ref(id)])]);
        let errors = content
            .profile_errors(&settings, &fields, &BTreeMap::new(), &account, &permissions)
            .await
            .unwrap();
        answers.push(errors["fields.favourite"].clone());
    }
    assert!(
        answers.iter().all(|answer| answer == &answers[0]),
        "{answers:?}"
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_viewable_reference_of_the_wrong_type_still_says_so(db: PgPool) {
    let content = Content::new(db.clone()).unwrap();
    content.create_type(&page()).await.unwrap();
    let news = ContentType {
        id: "news".into(),
        label: "News".into(),
        ..page()
    };
    content.create_type(&news).await.unwrap();
    let mut mine = field("favourite", "content", false);
    mine.content_types = vec!["news".into()];
    let (content, settings) = profile_with(&db, mine).await;
    let (account, permissions) = viewer();
    let public = saved_page(&content, true).await;
    let fields = BTreeMap::from([("favourite".to_owned(), vec![FieldValue::Ref(public)])]);
    let errors = content
        .profile_errors(&settings, &fields, &BTreeMap::new(), &account, &permissions)
        .await
        .unwrap();
    assert_eq!(
        errors["fields.favourite"],
        "Choose content of an allowed type."
    );
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn deleting_the_content_of_a_person_leaves_the_content_of_others(db: PgPool) {
    let owner = rustpal_auth::User::create(&db, "ann", "correct horse", &[])
        .await
        .unwrap();
    let content = Content::new(db.clone()).unwrap();
    content.create_type(&page()).await.unwrap();
    let mut node = Node::new("page", Some(owner));
    node.title = "Mine".into();
    let mine = content.save(node, Some(owner)).await.unwrap();
    let theirs = saved_page(&content, true).await;
    assert_eq!(content.owned_content(owner).await.unwrap(), 1);
    let mut tx = db.begin().await.unwrap();
    content
        .delete_owned_content(&mut tx, owner, None)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert!(content.load(mine).await.unwrap().is_none());
    assert!(content.load(theirs).await.unwrap().is_some());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn deleting_the_content_of_a_person_emits_a_deleted_event_for_each_piece(db: PgPool) {
    let owner = rustpal_auth::User::create(&db, "ann", "correct horse", &[])
        .await
        .unwrap();
    let admin = rustpal_auth::User::create(&db, "root", "correct horse", &[])
        .await
        .unwrap();
    let content = Content::new(db.clone()).unwrap();
    content.create_type(&page()).await.unwrap();
    let mut ids = vec![];
    for title in ["One", "Two"] {
        let mut node = Node::new("page", Some(owner));
        node.title = title.into();
        ids.push(content.save(node, Some(owner)).await.unwrap());
    }
    saved_page(&content, true).await;
    sqlx::query!("DELETE FROM jobs").execute(&db).await.unwrap();

    // A rolled-back deletion emits nothing.
    let mut tx = db.begin().await.unwrap();
    content
        .delete_owned_content(&mut tx, owner, Some(admin))
        .await
        .unwrap();
    tx.rollback().await.unwrap();
    let none = sqlx::query_scalar!("SELECT count(*) FROM jobs WHERE kind = 'content.event'")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(none, Some(0));

    let mut tx = db.begin().await.unwrap();
    content
        .delete_owned_content(&mut tx, owner, Some(admin))
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let payloads = sqlx::query_scalar!("SELECT payload FROM jobs WHERE kind = 'content.event'")
        .fetch_all(&db)
        .await
        .unwrap();
    let mut events: Vec<rustpal_core::ContentEvent> = payloads
        .into_iter()
        .map(|payload| serde_json::from_value(payload).unwrap())
        .collect();
    events.sort_by_key(|event| event.entity);
    assert_eq!(events.len(), 2);
    for (event, id) in events.iter().zip(&ids) {
        assert_eq!(event.kind, rustpal_core::ContentEventKind::Deleted);
        assert_eq!(event.entity, *id);
        assert_eq!(event.content_type, "page");
        assert_eq!(event.actor, Some(admin.0));
        assert!(!event.uuid.is_empty());
    }
}

async fn answered(db: &PgPool, content: &Content) -> AccountSettings {
    let original = content.account_settings().await.unwrap();
    let with_bio = AccountSettings {
        registration: Registration::AdminsOnly,
        fields: vec![field("bio", "text", false), field("city", "text", false)],
        ..Default::default()
    };
    content
        .save_account_settings(&original, &with_bio, &[])
        .await
        .unwrap();
    let ann = rustpal_auth::User::create(db, "ann", "correct horse", &[])
        .await
        .unwrap();
    let values = serde_json::json!({ "bio": [{ "type": "text", "value": "Hello" }] });
    rustpal_auth::User::set_fields(db, ann, &values)
        .await
        .unwrap();
    with_bio
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn removing_a_field_that_people_answered_needs_a_confirmation(db: PgPool) {
    let content = Content::new(db.clone()).unwrap();
    let with_bio = answered(&db, &content).await;
    let without = AccountSettings {
        fields: vec![field("city", "text", false)],
        ..with_bio.clone()
    };
    let Err(Error::Invalid(errors)) = content
        .save_account_settings(&with_bio, &without, &[])
        .await
    else {
        panic!("saved");
    };
    assert!(errors["form"].contains("bio"), "{errors:?}");
    assert_eq!(content.profile_answers().await.unwrap()["bio"], 1);
    // A field that nobody answered goes without a question.
    let without_city = AccountSettings {
        fields: vec![field("bio", "text", false)],
        ..with_bio.clone()
    };
    content
        .save_account_settings(&with_bio, &without_city, &[])
        .await
        .unwrap();
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_removed_field_added_again_with_another_type_starts_empty(db: PgPool) {
    let content = Content::new(db.clone()).unwrap();
    let with_bio = answered(&db, &content).await;
    let without = AccountSettings {
        fields: vec![field("city", "text", false)],
        ..with_bio.clone()
    };
    content
        .save_account_settings(&with_bio, &without, &["bio".into()])
        .await
        .unwrap();
    let as_number = AccountSettings {
        fields: vec![field("city", "text", false), field("bio", "integer", false)],
        ..with_bio
    };
    content
        .save_account_settings(&without, &as_number, &[])
        .await
        .unwrap();
    assert!(content.profile_answers().await.unwrap().is_empty());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn answers_left_by_an_earlier_removal_do_not_come_back_under_a_new_field(db: PgPool) {
    let content = Content::new(db.clone()).unwrap();
    let original = content.account_settings().await.unwrap();
    let ann = rustpal_auth::User::create(&db, "ann", "correct horse", &[])
        .await
        .unwrap();
    // As an older version left it: an answer that no field has.
    let orphan = serde_json::json!({ "bio": [{ "type": "text", "value": "Hello" }] });
    rustpal_auth::User::set_fields(&db, ann, &orphan)
        .await
        .unwrap();
    let changed = AccountSettings {
        fields: vec![field("bio", "integer", false)],
        ..original.clone()
    };
    content
        .save_account_settings(&original, &changed, &[])
        .await
        .unwrap();
    let (_, stored) = rustpal_auth::User::profile(&db, ann).await.unwrap();
    assert_eq!(stored, serde_json::json!({}));
}
