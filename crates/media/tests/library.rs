#![allow(clippy::unwrap_used)]

use std::{io::Cursor, sync::Arc};

use image::{ImageFormat, RgbImage};
use object_store::{ObjectStore, ObjectStoreExt, memory::InMemory};
use rustpal_cache::{Cache, Snapshot};
use rustpal_core::CacheMetadata;
use rustpal_entity::Error as EntityError;
use rustpal_media::{Error, ImageStyle, MediaFile, MediaLibrary, Upload};
use sqlx::PgPool;

fn photo() -> Upload {
    let mut bytes = Cursor::new(Vec::new());
    RgbImage::new(1000, 500)
        .write_to(&mut bytes, ImageFormat::Png)
        .unwrap();
    Upload {
        file_name: "Fjord.PNG".into(),
        bytes: bytes.into_inner(),
        alt: "A fjord".into(),
    }
}

fn document(file_name: &str) -> Upload {
    Upload {
        file_name: file_name.into(),
        bytes: b"hello".to_vec(),
        alt: String::new(),
    }
}

async fn read(library: &MediaLibrary, url: &str) -> Option<Vec<u8>> {
    let file = library
        .open(url.strip_prefix("/files/").unwrap())
        .await
        .ok()?;
    Some(file.contents.bytes().await.unwrap().to_vec())
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn images_are_offered_in_several_sizes(db: PgPool) {
    let library = MediaLibrary::new(db, Arc::new(InMemory::new()));
    let id = library.upload(photo(), None).await.unwrap();
    let media = library.get(id).await.unwrap();
    assert_eq!(media.name, "Fjord");
    let alt = "A fjord".to_owned();
    assert_eq!(
        media.file,
        MediaFile::Image {
            alt,
            width: 1000,
            height: 500
        }
    );

    let copies: Vec<_> = media.srcset().split(", ").map(str::to_owned).collect();
    assert_eq!(copies.len(), 3);
    for copy in copies {
        assert!(
            read(&library, copy.split(' ').next().unwrap())
                .await
                .is_some()
        );
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn only_public_files_can_be_opened(db: PgPool) {
    let library = MediaLibrary::new(db, Arc::new(InMemory::new()));
    let id = library.upload(photo(), None).await.unwrap();
    let url = library.get(id).await.unwrap().url();
    let key = url
        .strip_prefix("/files/")
        .unwrap()
        .split('-')
        .next()
        .unwrap();
    for name in [
        key,
        &format!("../originals/{key}"),
        &format!("x/../../originals/{key}.jpg"),
        "",
    ] {
        assert!(library.open(name).await.is_err(), "{name}");
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn unsuitable_files_are_refused(db: PgPool) {
    let library = MediaLibrary::new(db, Arc::new(InMemory::new()));
    let mut without_alt = photo();
    without_alt.alt = " ".into();
    let mut damaged = photo();
    damaged.bytes.truncate(100);
    for (upload, field) in [
        (without_alt, "alt"),
        (damaged, "file"),
        (document("page.html"), "file"),
        (document("logo.svg"), "file"),
        (document("no extension"), "file"),
    ] {
        let name = upload.file_name.clone();
        let result = library.upload(upload, None).await;
        let Err(Error::Entity(EntityError::Invalid(errors))) = result else {
            panic!("{name}")
        };
        assert!(errors.contains_key(field), "{name}");
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn media_can_be_found_changed_and_deleted(db: PgPool) {
    let files: Arc<dyn ObjectStore> = Arc::new(InMemory::new());
    let library = MediaLibrary::new(db.clone(), files);
    let photo = library.upload(photo(), None).await.unwrap();
    let report = library.upload(document("Report.PDF"), None).await.unwrap();
    let find = async |text: &str, images_only| {
        let found = library.search(text, images_only, 1).await.unwrap();
        found.into_iter().map(|media| media.id).collect::<Vec<_>>()
    };
    assert_eq!(find("", false).await, [report, photo]);
    assert_eq!(find("", true).await, [photo]);
    assert_eq!(find("A FJ", false).await, [photo]);

    let media = library.get(photo).await.unwrap();
    let cache = Cache::new(db.clone(), 10);
    let metadata = CacheMetadata::default().with_tag(media.cache_tag());
    cache.set(
        "page".into(),
        (),
        &metadata,
        Snapshot::take(&db).await.unwrap(),
    );
    library.update(&media, "Lake", "A lake").await.unwrap();
    assert!(cache.get("page").await.unwrap().is_none());
    assert_eq!(find("lake", false).await, [photo]);

    library.delete(&media).await.unwrap();
    assert!(find("", true).await.is_empty());
    assert_eq!(read(&library, &media.url()).await, None);
}

fn sized(width: u32, height: u32) -> Upload {
    let mut bytes = Cursor::new(Vec::new());
    RgbImage::new(width, height)
        .write_to(&mut bytes, ImageFormat::Png)
        .unwrap();
    Upload {
        file_name: "Sized.png".into(),
        bytes: bytes.into_inner(),
        alt: "Sized".into(),
    }
}

/// Opens a link to a styled image, as the site does.
async fn open_styled(library: &MediaLibrary, url: &str) -> Option<Vec<u8>> {
    let path = url.strip_prefix("/files/styles/")?;
    let (style, name) = path.split_once('/')?;
    let file = library.open_styled(style, name).await.ok()?;
    Some(file.contents.bytes().await.unwrap().to_vec())
}

async fn styled_files(files: &Arc<dyn ObjectStore>) -> Vec<String> {
    use object_store::path::Path;
    let mut folders = vec![Path::from("styles")];
    let mut found = Vec::new();
    while let Some(folder) = folders.pop() {
        let listing = files.list_with_delimiter(Some(&folder)).await.unwrap();
        folders.extend(listing.common_prefixes);
        found.extend(
            listing
                .objects
                .into_iter()
                .map(|meta| meta.location.to_string()),
        );
    }
    found
}

fn thumbnail() -> ImageStyle {
    ImageStyle {
        id: "thumbnail".into(),
        label: "Thumbnail".into(),
        width: 150,
        height: Some(150),
        crop: true,
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn styles_exist_from_the_start(db: PgPool) {
    let library = MediaLibrary::new(db, Arc::new(InMemory::new()));
    let ids: Vec<_> = library
        .styles()
        .await
        .unwrap()
        .into_iter()
        .map(|style| style.id)
        .collect();
    assert_eq!(ids, ["large", "medium", "thumbnail", "wide"]);
    assert_eq!(library.style("thumbnail").await.unwrap(), Some(thumbnail()));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_styled_image_has_the_exact_size_of_its_style(db: PgPool) {
    let library = MediaLibrary::new(db, Arc::new(InMemory::new()));
    let id = library.upload(photo(), None).await.unwrap();
    let media = library.get(id).await.unwrap();
    let styles = library.styles().await.unwrap();
    let size = |id: &str| {
        let style = styles.iter().find(|style| style.id == id).unwrap();
        (
            media.style_url(style).unwrap(),
            media.style_size(style).unwrap(),
        )
    };
    // The photo is 1000 by 500 pixels.
    for (style, expected) in [
        ("thumbnail", (150, 150)),
        ("medium", (400, 200)),
        // Never larger than the original.
        ("large", (800, 400)),
        ("wide", (1000, 500)),
    ] {
        let (url, planned) = size(style);
        assert_eq!(planned, expected, "{style}");
        let image = image::load_from_memory(&open_styled(&library, &url).await.unwrap()).unwrap();
        assert_eq!((image.width(), image.height()), expected, "{style}");
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_styled_image_is_made_once(db: PgPool) {
    let files: Arc<dyn ObjectStore> = Arc::new(InMemory::new());
    let library = MediaLibrary::new(db, files.clone());
    let id = library.upload(photo(), None).await.unwrap();
    let url = library
        .get(id)
        .await
        .unwrap()
        .style_url(&thumbnail())
        .unwrap();
    assert!(styled_files(&files).await.is_empty());

    let first = open_styled(&library, &url).await.unwrap();
    assert_eq!(styled_files(&files).await.len(), 1);
    // A second request is answered from the store: even without the original,
    // which is where it would otherwise be made from.
    let key = url
        .split('/')
        .next_back()
        .unwrap()
        .split('-')
        .next()
        .unwrap();
    files
        .delete(&object_store::path::Path::from(format!("originals/{key}")))
        .await
        .unwrap();
    assert_eq!(open_styled(&library, &url).await.unwrap(), first);
    assert_eq!(styled_files(&files).await.len(), 1);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn moving_the_focal_point_changes_the_link(db: PgPool) {
    let library = MediaLibrary::new(db, Arc::new(InMemory::new()));
    let id = library.upload(photo(), None).await.unwrap();
    let media = library.get(id).await.unwrap();
    assert_eq!(media.focal_point, (0.5, 0.5));
    let old = media.style_url(&thumbnail()).unwrap();
    assert!(open_styled(&library, &old).await.is_some());

    library.set_focal_point(&media, 0.1, 0.9).await.unwrap();
    let moved = library.get(id).await.unwrap();
    assert_eq!(moved.focal_point, (0.1, 0.9));
    let new = moved.style_url(&thumbnail()).unwrap();
    assert_ne!(old, new);
    assert!(open_styled(&library, &new).await.is_some());
    assert!(open_styled(&library, &old).await.is_none());

    for (x, y) in [(1.5, 0.5), (0.5, -0.1), (f32::NAN, 0.5)] {
        assert!(library.set_focal_point(&moved, x, y).await.is_err());
    }
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn changing_a_style_changes_the_link(db: PgPool) {
    let library = MediaLibrary::new(db, Arc::new(InMemory::new()));
    let id = library.upload(photo(), None).await.unwrap();
    let media = library.get(id).await.unwrap();
    let original = thumbnail();
    let old = media.style_url(&original).unwrap();
    let changed = ImageStyle {
        width: 120,
        height: Some(120),
        ..original.clone()
    };
    library.update_style(&original, &changed).await.unwrap();
    let new = media.style_url(&changed).unwrap();
    assert_ne!(old, new);
    assert!(open_styled(&library, &new).await.is_some());
    assert!(open_styled(&library, &old).await.is_none());

    // Someone else's change in between is not overwritten.
    let result = library.update_style(&original, &changed).await;
    assert!(matches!(result, Err(Error::Entity(EntityError::Conflict))));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn unknown_styles_and_documents_are_not_found(db: PgPool) {
    let library = MediaLibrary::new(db, Arc::new(InMemory::new()));
    let id = library.upload(photo(), None).await.unwrap();
    let media = library.get(id).await.unwrap();
    let url = media.style_url(&thumbnail()).unwrap();
    let name = url.rsplit('/').next().unwrap();
    assert!(open_styled(&library, &url).await.is_some());

    let missing = ImageStyle {
        id: "missing".into(),
        ..thumbnail()
    };
    let unknown = media.style_url(&missing).unwrap();
    assert!(open_styled(&library, &unknown).await.is_none());
    let (stem, extension) = name.rsplit_once('.').unwrap();
    for bad in [
        format!("{stem}0.{extension}"),
        format!("{}-00000000.{extension}", stem.split('-').next().unwrap()),
        format!("nokey-{}.{extension}", stem.split('-').nth(1).unwrap()),
        format!("{stem}.gif"),
        stem.to_owned(),
        "../x".to_owned(),
    ] {
        assert!(
            library.open_styled("thumbnail", &bad).await.is_err(),
            "{bad}"
        );
    }
    assert!(library.open_styled("..", name).await.is_err());

    let report = library.upload(document("Report.PDF"), None).await.unwrap();
    let report = library.get(report).await.unwrap();
    assert_eq!(report.style_url(&thumbnail()), None);
    let fake = format!(
        "{}-{}.pdf",
        report.url().rsplit('/').next().unwrap(),
        "00000000"
    );
    assert!(library.open_styled("thumbnail", &fake).await.is_err());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn deleting_an_image_deletes_its_styled_files(db: PgPool) {
    let files: Arc<dyn ObjectStore> = Arc::new(InMemory::new());
    let library = MediaLibrary::new(db, files.clone());
    let first = library.upload(photo(), None).await.unwrap();
    let second = library.upload(sized(300, 300), None).await.unwrap();
    let mut media = Vec::new();
    for id in [first, second] {
        let item = library.get(id).await.unwrap();
        for style in library.styles().await.unwrap() {
            open_styled(&library, &item.style_url(&style).unwrap())
                .await
                .unwrap();
        }
        media.push(item);
    }
    assert_eq!(styled_files(&files).await.len(), 8);

    library.delete(&media[0]).await.unwrap();
    let left = styled_files(&files).await;
    assert_eq!(left.len(), 4);
    let key = media[1].style_url(&thumbnail()).unwrap();
    let key = key.rsplit('/').next().unwrap().split('-').next().unwrap();
    assert!(left.iter().all(|path| path.contains(key)));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn many_requests_for_a_new_file_make_it_once(db: PgPool) {
    let files: Arc<dyn ObjectStore> = Arc::new(InMemory::new());
    let library = MediaLibrary::new(db, files.clone());
    let id = library.upload(sized(1500, 1000), None).await.unwrap();
    let url = library
        .get(id)
        .await
        .unwrap()
        .style_url(&thumbnail())
        .unwrap();
    // The store numbers its writes, so the styled file must be the next one
    // after a marker, and a second marker the one after that.
    let number = |tag: Option<String>| -> u32 { tag.unwrap().trim_matches('"').parse().unwrap() };
    let marker = async |name: &str| {
        let path = object_store::path::Path::from(name);
        files.put(&path, "x".into()).await.unwrap();
        number(files.head(&path).await.unwrap().e_tag)
    };
    let before = marker("before").await;
    let requests: Vec<_> = (0..40)
        .map(|_| {
            let (library, url) = (library.clone(), url.clone());
            tokio::spawn(async move { open_styled(&library, &url).await })
        })
        .collect();
    let mut made = Vec::new();
    for request in requests {
        made.push(request.await.unwrap().unwrap());
    }
    assert!(made.windows(2).all(|pair| pair[0] == pair[1]));
    let found = styled_files(&files).await;
    assert_eq!(found.len(), 1);
    let styled = object_store::path::Path::from(found[0].as_str());
    let styled = number(files.head(&styled).await.unwrap().e_tag);
    assert_eq!(styled, before + 1);
    // Nothing was written again afterwards either.
    assert_eq!(marker("after").await, before + 2);
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_missing_original_is_not_found(db: PgPool) {
    let files: Arc<dyn ObjectStore> = Arc::new(InMemory::new());
    let library = MediaLibrary::new(db, files.clone());
    let id = library.upload(photo(), None).await.unwrap();
    let url = library
        .get(id)
        .await
        .unwrap()
        .style_url(&thumbnail())
        .unwrap();
    let key = url.rsplit('/').next().unwrap().split('-').next().unwrap();
    files
        .delete(&object_store::path::Path::from(format!("originals/{key}")))
        .await
        .unwrap();
    let name = url.rsplit('/').next().unwrap();
    let result = library.open_styled("thumbnail", name).await;
    assert!(matches!(result, Err(Error::Entity(EntityError::NotFound))));
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn renaming_a_style_keeps_its_links_and_files(db: PgPool) {
    let files: Arc<dyn ObjectStore> = Arc::new(InMemory::new());
    let library = MediaLibrary::new(db, files.clone());
    let id = library.upload(photo(), None).await.unwrap();
    let media = library.get(id).await.unwrap();
    let url = media.style_url(&thumbnail()).unwrap();
    open_styled(&library, &url).await.unwrap();
    let renamed = ImageStyle {
        label: "Small picture".into(),
        ..thumbnail()
    };
    library.update_style(&thumbnail(), &renamed).await.unwrap();
    assert_eq!(media.style_url(&renamed).unwrap(), url);
    assert_eq!(styled_files(&files).await.len(), 1);
    assert!(open_styled(&library, &url).await.is_some());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn old_styled_files_are_removed_when_they_stop_working(db: PgPool) {
    let files: Arc<dyn ObjectStore> = Arc::new(InMemory::new());
    let library = MediaLibrary::new(db, files.clone());
    let id = library.upload(photo(), None).await.unwrap();
    let media = library.get(id).await.unwrap();
    open_styled(&library, &media.style_url(&thumbnail()).unwrap())
        .await
        .unwrap();
    assert_eq!(styled_files(&files).await.len(), 1);
    library.set_focal_point(&media, 0.1, 0.1).await.unwrap();
    assert!(styled_files(&files).await.is_empty());

    let media = library.get(id).await.unwrap();
    open_styled(&library, &media.style_url(&thumbnail()).unwrap())
        .await
        .unwrap();
    let wider = ImageStyle {
        width: 100,
        ..thumbnail()
    };
    library.update_style(&thumbnail(), &wider).await.unwrap();
    assert!(styled_files(&files).await.is_empty());

    open_styled(&library, &media.style_url(&wider).unwrap())
        .await
        .unwrap();
    library.delete_style(&wider).await.unwrap();
    assert!(styled_files(&files).await.is_empty());
    assert!(library.style("thumbnail").await.unwrap().is_none());
}

#[sqlx::test(migrator = "rustpal_db::MIGRATOR")]
async fn a_style_in_use_is_not_deleted(db: PgPool) {
    let library = MediaLibrary::new(db.clone(), Arc::new(InMemory::new()));
    sqlx::query("INSERT INTO config (name, data) VALUES ('content_type.news', $1)")
        .bind(serde_json::json!({
            "id": "news", "label": "News",
            "fields": [{ "name": "photo", "label": "Photo", "field_type": "media",
                "image_style": "medium" }],
        }))
        .execute(&db)
        .await
        .unwrap();
    let medium = library.style("medium").await.unwrap().unwrap();
    let Err(Error::Entity(EntityError::Invalid(errors))) = library.delete_style(&medium).await
    else {
        panic!()
    };
    assert!(errors["form"].contains("News"), "{errors:?}");
    assert!(library.style("medium").await.unwrap().is_some());

    sqlx::query("DELETE FROM config WHERE name = 'content_type.news'")
        .execute(&db)
        .await
        .unwrap();
    library.delete_style(&medium).await.unwrap();
    assert!(library.style("medium").await.unwrap().is_none());
}
