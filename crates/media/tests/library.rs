#![allow(clippy::unwrap_used)]

use std::{io::Cursor, sync::Arc};

use image::{ImageFormat, RgbImage};
use object_store::{ObjectStore, memory::InMemory};
use rustpal_cache::{Cache, Snapshot};
use rustpal_core::CacheMetadata;
use rustpal_entity::Error as EntityError;
use rustpal_media::{Error, MediaFile, MediaLibrary, Upload};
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
