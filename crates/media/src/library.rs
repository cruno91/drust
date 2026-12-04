use std::{path::Path as FilePath, sync::Arc};

use object_store::{ObjectStore, ObjectStoreExt, path::Path};
use rustpal_auth::UserId;
use rustpal_cache::invalidate;
use rustpal_core::{EntityId, FieldValue};
use rustpal_entity::{Error as EntityError, Fields, LANGCODE, create_entity, update_entity};
use sqlx::{PgPool, types::Json};
use tokio::{sync::Semaphore, task::spawn_blocking};

use crate::{
    Media, MediaFile,
    image::{is_supported, make_copies},
};

/// Number of results on a page of the library.
pub const PAGE_SIZE: i64 = 24;

/// Resizing takes a lot of memory, so only this many images wait at a time.
const RESIZING_AT_ONCE: usize = 2;

const ALT: &str = "alt";

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Entity(#[from] EntityError),
    #[error("could not read or write a file")]
    Files(#[from] object_store::Error),
    #[error("image task failed")]
    Task(#[from] tokio::task::JoinError),
}

impl From<sqlx::Error> for Error {
    fn from(error: sqlx::Error) -> Self {
        Self::Entity(error.into())
    }
}

/// A file to add to the library.
#[derive(Debug, Clone, Default)]
pub struct Upload {
    pub file_name: String,
    pub bytes: Vec<u8>,
    /// Description for people who cannot see the image.
    pub alt: String,
}

/// A file being sent to a visitor.
pub struct OpenFile {
    pub contents: object_store::GetResult,
    pub content_type: &'static str,
    /// Whether browsers may show it, instead of saving it.
    pub inline: bool,
}

/// Stores files, and what is known about them.
#[derive(Clone)]
pub struct MediaLibrary {
    db: PgPool,
    files: Arc<dyn ObjectStore>,
    resizing: Arc<Semaphore>,
}

impl MediaLibrary {
    pub fn new(db: PgPool, files: Arc<dyn ObjectStore>) -> Self {
        Self {
            db,
            files,
            resizing: Arc::new(Semaphore::new(RESIZING_AT_ONCE)),
        }
    }

    pub async fn upload(&self, upload: Upload, owner: Option<UserId>) -> Result<EntityId> {
        let key = format!("{:032x}", rand::random::<u128>());
        let bytes = i64::try_from(upload.bytes.len()).unwrap_or(i64::MAX);
        let path = FilePath::new(&upload.file_name);
        let name = path
            .file_stem()
            .and_then(|name| name.to_str())
            .unwrap_or("File")
            .trim();

        let (bundle, extension, size, fields) = if is_supported(&upload.bytes) {
            let alt = upload.alt.trim().to_owned();
            if alt.is_empty() {
                return Err(EntityError::invalid("alt", "Describe the image.").into());
            }
            let original = upload.bytes.clone();
            let copies = {
                let _permit = self.resizing.acquire().await;
                spawn_blocking(move || make_copies(&original)).await?
            };
            let copies = copies.map_err(|error| {
                tracing::info!(%error, "refused an image");
                EntityError::invalid("file", "This image is damaged or too large.")
            })?;
            for (width, copy) in copies.files {
                let name = format!("{key}-{width}.{}", copies.extension);
                self.files.put(&public(&name), copy.into()).await?;
            }
            // Kept for making other sizes later. Nobody can open it.
            self.files
                .put(&original_path(&key), upload.bytes.into())
                .await?;
            let fields = Fields::from([(ALT.to_owned(), vec![FieldValue::Text(alt)])]);
            (
                "image",
                copies.extension,
                Some((copies.width, copies.height)),
                fields,
            )
        } else {
            let extension = path.extension().and_then(|extension| extension.to_str());
            let extension = extension.map(str::to_lowercase).unwrap_or_default();
            let Some((extension, _)) = DOCUMENTS.iter().find(|(known, _)| *known == extension)
            else {
                let message =
                    "Choose a JPEG, PNG or WebP image, or a PDF, text or Office document.";
                return Err(EntityError::invalid("file", message).into());
            };
            self.files
                .put(&public(&format!("{key}.{extension}")), upload.bytes.into())
                .await?;
            ("document", *extension, None, Fields::new())
        };

        let mut tx = self.db.begin().await?;
        let id = create_entity(&mut tx, "media", bundle, owner, name, &fields).await?;
        let side = |side: u32| i32::try_from(side).unwrap_or(i32::MAX);
        sqlx::query!(
            "INSERT INTO media_file (entity_id, key, extension, bytes, width, height)
            VALUES ($1, $2, $3, $4, $5, $6)",
            id.0,
            key,
            extension,
            bytes,
            size.map(|(width, _)| side(width)),
            size.map(|(_, height)| side(height))
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(id)
    }

    pub async fn get(&self, id: EntityId) -> Result<Media> {
        self.by_ids(&[id])
            .await?
            .pop()
            .ok_or_else(|| EntityError::NotFound.into())
    }

    pub async fn by_ids(&self, ids: &[EntityId]) -> Result<Vec<Media>> {
        if ids.is_empty() {
            return Ok(vec![]);
        }
        let ids: Vec<_> = ids.iter().map(|id| id.0).collect();
        let rows = sqlx::query!(
            r#"SELECT entity.id, owner_id, title, fields AS "fields: Json<Fields>",
                key, extension, bytes, width, height
            FROM entity
            JOIN revision_translation ON revision_id = current_revision AND langcode = $1
            JOIN media_file ON entity_id = entity.id
            WHERE entity.id = ANY($2) ORDER BY entity.id DESC"#,
            LANGCODE,
            &ids
        )
        .fetch_all(&self.db)
        .await?;
        let media = rows.into_iter().map(|row| Media {
            id: EntityId(row.id),
            name: row.title,
            owner: row.owner_id.map(UserId),
            file: match (row.width, row.height) {
                (Some(width), Some(height)) => MediaFile::Image {
                    alt: match row.fields.0.get(ALT).map(Vec::as_slice) {
                        Some([FieldValue::Text(alt), ..]) => alt.clone(),
                        _ => String::new(),
                    },
                    width: width.unsigned_abs(),
                    height: height.unsigned_abs(),
                },
                _ => MediaFile::Document,
            },
            bytes: row.bytes,
            key: row.key,
            extension: row.extension,
        });
        Ok(media.collect())
    }

    /// Finds media by name or description, newest first, counting pages from 1.
    pub async fn search(&self, text: &str, images_only: bool, page: u32) -> Result<Vec<Media>> {
        let ids = sqlx::query_scalar!(
            "SELECT entity.id FROM entity
            JOIN revision_translation ON revision_id = current_revision AND langcode = $1
            WHERE entity_type = 'media' AND (bundle = 'image' OR NOT $2)
                AND strpos(lower(title || ' ' || coalesce(fields -> 'alt' -> 0 ->> 'value', '')),
                    lower($3)) > 0
            ORDER BY entity.id DESC LIMIT $4 OFFSET $5",
            LANGCODE,
            images_only,
            text.trim(),
            PAGE_SIZE,
            i64::from(page.max(1) - 1) * PAGE_SIZE
        )
        .fetch_all(&self.db)
        .await?;
        self.by_ids(&ids.into_iter().map(EntityId).collect::<Vec<_>>())
            .await
    }

    pub async fn update(&self, media: &Media, name: &str, alt: &str) -> Result<()> {
        let (name, alt) = (name.trim(), alt.trim());
        if name.is_empty() {
            return Err(EntityError::invalid("name", "Enter a name.").into());
        }
        let mut fields = Fields::new();
        if matches!(media.file, MediaFile::Image { .. }) {
            if alt.is_empty() {
                return Err(EntityError::invalid("alt", "Describe the image.").into());
            }
            fields.insert(ALT.into(), vec![FieldValue::Text(alt.into())]);
        }
        let mut tx = self.db.begin().await?;
        update_entity(&mut tx, media.id, name, &fields).await?;
        invalidate(&mut tx, &[media.cache_tag()]).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Deletes the media and its files. It disappears from content that uses it.
    pub async fn delete(&self, media: &Media) -> Result<()> {
        let mut tx = self.db.begin().await?;
        sqlx::query!(
            "DELETE FROM entity WHERE id = $1 AND entity_type = 'media'",
            media.id.0
        )
        .execute(&mut *tx)
        .await?;
        invalidate(&mut tx, &[media.cache_tag()]).await?;
        tx.commit().await?;

        let mut paths: Vec<_> = media.file_names().iter().map(|name| public(name)).collect();
        if matches!(media.file, MediaFile::Image { .. }) {
            paths.push(original_path(&media.key));
        }
        for path in paths {
            if let Err(error) = self.files.delete(&path).await {
                tracing::warn!(%error, %path, "could not delete a file");
            }
        }
        Ok(())
    }

    /// Content that uses the media now, or will once a waiting draft is
    /// published. Earlier versions do not count.
    pub async fn used_by(&self, media: &Media) -> Result<Vec<i64>> {
        let ids = sqlx::query_scalar!(
            r#"SELECT entity_id AS "id!" FROM entity_ref WHERE target_id = $1
            UNION
            SELECT entity.id FROM entity
            JOIN revision_translation ON revision_id = latest_revision
            CROSS JOIN jsonb_each(fields) AS field
            CROSS JOIN jsonb_array_elements(field.value) AS item
            WHERE latest_revision <> current_revision AND (
                item = jsonb_build_object('type', 'ref', 'value', $1::bigint)
                OR strpos(item ->> 'value', '<img data-media="' || $1::bigint || '"') > 0
            )
            ORDER BY 1"#,
            media.id.0
        )
        .fetch_all(&self.db)
        .await?;
        Ok(ids)
    }

    /// Opens a file by the name in its link.
    pub async fn open(&self, name: &str) -> Result<OpenFile> {
        let is_safe = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '.');
        let extension = name.rsplit('.').next().unwrap_or_default();
        let content_type = match extension {
            "jpg" => Some("image/jpeg"),
            "png" => Some("image/png"),
            _ => DOCUMENTS
                .iter()
                .find(|(known, _)| *known == extension)
                .map(|(_, kind)| *kind),
        };
        let Some(content_type) = content_type.filter(|_| name.chars().all(is_safe)) else {
            return Err(EntityError::NotFound.into());
        };
        let contents = match self.files.get(&public(name)).await {
            Err(object_store::Error::NotFound { .. }) => return Err(EntityError::NotFound.into()),
            result => result?,
        };
        let inline = matches!(extension, "jpg" | "png" | "pdf");
        Ok(OpenFile {
            contents,
            content_type,
            inline,
        })
    }
}

/// Documents that can be uploaded, by extension.
const DOCUMENTS: [(&str, &str); 9] = [
    ("pdf", "application/pdf"),
    ("txt", "text/plain; charset=utf-8"),
    ("csv", "text/csv; charset=utf-8"),
    (
        "docx",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
    ),
    (
        "xlsx",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    ),
    (
        "pptx",
        "application/vnd.openxmlformats-officedocument.presentationml.presentation",
    ),
    ("odt", "application/vnd.oasis.opendocument.text"),
    ("ods", "application/vnd.oasis.opendocument.spreadsheet"),
    ("odp", "application/vnd.oasis.opendocument.presentation"),
];

fn public(name: &str) -> Path {
    Path::from(format!("public/{name}"))
}

fn original_path(key: &str) -> Path {
    Path::from(format!("originals/{key}"))
}
