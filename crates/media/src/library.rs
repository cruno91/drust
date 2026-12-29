use std::{
    collections::HashMap,
    path::Path as FilePath,
    sync::{Arc, Mutex},
};

use object_store::{ObjectStore, ObjectStoreExt, path::Path};
use rustpal_auth::UserId;
use rustpal_cache::invalidate;
use rustpal_core::{EntityId, FieldValue};
use rustpal_entity::{
    Error as EntityError, Fields, LANGCODE, config, create_entity, update_entity,
};
use sqlx::{PgConnection, PgPool, types::Json};
use tokio::{sync::Semaphore, task::spawn_blocking};

use crate::{
    IMAGE_STYLE_PREFIX, ImageStyle, Media, MediaFile,
    image::{is_supported, make_copies, make_styled},
};

/// Number of results on a page of the library.
pub const PAGE_SIZE: i64 = 24;

/// Resizing takes a lot of memory, so only this many images wait at a time.
const RESIZING_AT_ONCE: usize = 2;

const STYLES: &str = "styles";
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
    /// Styled files that are being made, so that each is made only once.
    making: Making,
}

impl MediaLibrary {
    pub fn new(db: PgPool, files: Arc<dyn ObjectStore>) -> Self {
        Self {
            db,
            files,
            resizing: Arc::new(Semaphore::new(RESIZING_AT_ONCE)),
            making: Arc::default(),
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
                key, extension, bytes, width, height, focal_x, focal_y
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
            focal_point: (row.focal_x, row.focal_y),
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

    /// Deletes the media and its files, unless content uses it. Returns whether
    /// it was deleted. The check is part of the same transaction as the delete,
    /// and waits for content that is being saved with the file.
    pub async fn delete(&self, media: &Media) -> Result<bool> {
        let mut tx = self.db.begin().await?;
        // Saving content that refers to the file holds a share of this row.
        sqlx::query!(
            "SELECT id FROM entity WHERE id = $1 AND entity_type = 'media' FOR UPDATE",
            media.id.0
        )
        .fetch_optional(&mut *tx)
        .await?;
        if !used_by_in(&mut tx, media.id).await?.is_empty() {
            return Ok(false);
        }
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
        if matches!(media.file, MediaFile::Image { .. })
            && let Err(error) = self.delete_styled_files(&media.key).await
        {
            tracing::warn!(%error, "could not delete styled files");
        }
        for path in paths {
            if let Err(error) = self.files.delete(&path).await {
                tracing::warn!(%error, %path, "could not delete a file");
            }
        }
        Ok(true)
    }

    /// Deletes every file below the folder.
    async fn delete_folder(&self, folder: &Path) -> Result<(), object_store::Error> {
        let mut folders = vec![folder.clone()];
        while let Some(folder) = folders.pop() {
            let listing = self.files.list_with_delimiter(Some(&folder)).await?;
            folders.extend(listing.common_prefixes);
            for file in listing.objects {
                self.files.delete(&file.location).await?;
            }
        }
        Ok(())
    }

    /// Deletes the styled files of an image, in every style.
    async fn delete_styled_files(&self, key: &str) -> Result<(), object_store::Error> {
        let styles = self
            .files
            .list_with_delimiter(Some(&Path::from(STYLES)))
            .await?;
        for style in styles.common_prefixes {
            self.delete_folder(&style.clone().join(key)).await?;
        }
        Ok(())
    }

    /// Moves the focal point of an image. Both are fractions from 0 to 1 of
    /// the width and height, from the top left.
    pub async fn set_focal_point(&self, media: &Media, x: f32, y: f32) -> Result<()> {
        let valid = |value: f32| (0.0..=1.0).contains(&value);
        if !matches!(media.file, MediaFile::Image { .. }) || !valid(x) || !valid(y) {
            return Err(EntityError::invalid("focal_point", "Choose a point on the image.").into());
        }
        let mut tx = self.db.begin().await?;
        sqlx::query!(
            "UPDATE media_file SET focal_x = $2, focal_y = $3 WHERE entity_id = $1",
            media.id.0,
            x,
            y
        )
        .execute(&mut *tx)
        .await?;
        invalidate(&mut tx, &[media.cache_tag()]).await?;
        tx.commit().await?;
        // The old links no longer work, so their files are not needed.
        if let Err(error) = self.delete_styled_files(&media.key).await {
            tracing::warn!(%error, "could not delete styled files");
        }
        Ok(())
    }

    /// All image styles, by ID.
    pub async fn styles(&self) -> Result<Vec<ImageStyle>> {
        Ok(config::list(&self.db, IMAGE_STYLE_PREFIX).await?)
    }

    pub async fn style(&self, id: &str) -> Result<Option<ImageStyle>> {
        Ok(config::get(&self.db, &format!("{IMAGE_STYLE_PREFIX}{id}")).await?)
    }

    pub async fn create_style(&self, style: &ImageStyle) -> Result<()> {
        style.check()?;
        let mut tx = self.db.begin().await?;
        config::create(&mut tx, &format!("{IMAGE_STYLE_PREFIX}{}", style.id), style).await?;
        tx.commit().await?;
        Ok(())
    }

    /// Changes a style. `original` is the version that was edited. Images in
    /// the style get new links, so pages that show them are rebuilt.
    pub async fn update_style(&self, original: &ImageStyle, changed: &ImageStyle) -> Result<()> {
        changed.check()?;
        if changed.id != original.id {
            return Err(EntityError::invalid("id", "The ID cannot be changed.").into());
        }
        let mut tx = self.db.begin().await?;
        config::update(
            &mut tx,
            &format!("{IMAGE_STYLE_PREFIX}{}", original.id),
            original,
            changed,
        )
        .await?;
        invalidate(&mut tx, &[changed.cache_tag()]).await?;
        tx.commit().await?;
        let shape = |style: &ImageStyle| (style.width, style.height, style.crop);
        if shape(original) != shape(changed) {
            self.delete_style_files(&changed.id).await;
        }
        Ok(())
    }

    async fn delete_style_files(&self, id: &str) {
        let folder = Path::from(format!("{STYLES}/{id}"));
        if let Err(error) = self.delete_folder(&folder).await {
            tracing::warn!(%error, %folder, "could not delete styled files");
        }
    }

    /// Deletes a style, unless a media field still uses it. The check is part
    /// of the same transaction as the delete.
    pub async fn delete_style(&self, style: &ImageStyle) -> Result<()> {
        let mut tx = self.db.begin().await?;
        // Waits for content types that are being saved with this style.
        sqlx::query!(
            "SELECT name FROM config WHERE name = $1 FOR UPDATE",
            format!("{IMAGE_STYLE_PREFIX}{}", style.id)
        )
        .fetch_optional(&mut *tx)
        .await?;
        let users = sqlx::query_scalar!(
            r#"SELECT data ->> 'label' AS "label!" FROM config
            WHERE starts_with(name, 'content_type.') AND EXISTS (
                SELECT 1 FROM jsonb_array_elements(data -> 'fields') AS field
                WHERE field ->> 'image_style' = $1)
            ORDER BY name"#,
            style.id
        )
        .fetch_all(&mut *tx)
        .await?;
        if !users.is_empty() {
            let message = format!(
                "This style is used by {}. Choose another style there first.",
                users.join(", ")
            );
            return Err(EntityError::invalid("form", message).into());
        }
        config::delete(&mut tx, &format!("{IMAGE_STYLE_PREFIX}{}", style.id)).await?;
        invalidate(&mut tx, &[style.cache_tag()]).await?;
        tx.commit().await?;
        self.delete_style_files(&style.id).await;
        Ok(())
    }

    /// Opens an image in a style by the name in its link. Only the current
    /// version of an existing image in an existing style can be opened, so
    /// nobody can make the site generate files that nothing links to. The file
    /// is made the first time it is asked for.
    pub async fn open_styled(&self, style: &str, name: &str) -> Result<OpenFile> {
        let not_found = || Error::from(EntityError::NotFound);
        let is_safe = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '.');
        let (stem, extension) = name.rsplit_once('.').ok_or_else(not_found)?;
        let (key, version) = stem.rsplit_once('-').ok_or_else(not_found)?;
        let content_type = match extension {
            "jpg" => "image/jpeg",
            "png" => "image/png",
            _ => return Err(not_found()),
        };
        if !name.chars().all(is_safe) {
            return Err(not_found());
        }
        let id = sqlx::query_scalar!("SELECT entity_id FROM media_file WHERE key = $1", key)
            .fetch_optional(&self.db)
            .await?
            .ok_or_else(not_found)?;
        let media = self.get(EntityId(id)).await?;
        let style = self.style(style).await?.ok_or_else(not_found)?;
        let current = media.style_name(&style) == name && media.style_version(&style) == version;
        if !current || media.extension != extension {
            return Err(not_found());
        }

        let path = Path::from(format!("{STYLES}/{}/{key}/{version}.{extension}", style.id));
        let contents = match self.files.get(&path).await {
            Err(object_store::Error::NotFound { .. }) => {
                match self
                    .make_styled(&media, style, &path, extension == "png")
                    .await?
                {
                    // Served as made: the file may be deleted at any moment.
                    Some(made) => from_bytes(made).await?,
                    None => match self.files.get(&path).await {
                        Err(object_store::Error::NotFound { .. }) => {
                            return Err(EntityError::NotFound.into());
                        }
                        result => result?,
                    },
                }
            }
            result => result?,
        };
        Ok(OpenFile {
            contents,
            content_type,
            inline: true,
        })
    }

    /// Makes a styled file and stores it, unless another request has just
    /// done so, which gives `None`. Requests for the same file wait for the
    /// first, and the original is only read when there is room to resize it.
    async fn make_styled(
        &self,
        media: &Media,
        style: ImageStyle,
        path: &Path,
        png: bool,
    ) -> Result<Option<Vec<u8>>> {
        let guard = MakingGuard::new(&self.making, path);
        let _turn = guard.lock.clone().lock_owned().await;
        if self.files.head(path).await.is_ok() {
            return Ok(None);
        }
        let _permit = self.resizing.acquire().await;
        let original = match self.files.get(&original_path(&media.key)).await {
            Err(object_store::Error::NotFound { .. }) => {
                tracing::warn!(key = media.key, "the original of an image is missing");
                return Err(EntityError::NotFound.into());
            }
            result => result?.bytes().await?,
        };
        let focal = media.focal_point;
        let made = spawn_blocking(move || make_styled(&original, &style, focal, png)).await?;
        let made = made.map_err(|error| {
            tracing::warn!(%error, "could not make a styled image");
            EntityError::NotFound
        })?;
        self.files.put(path, made.clone().into()).await?;
        Ok(Some(made))
    }

    /// Content that uses the media now, or will once a waiting draft is
    /// published. Earlier versions do not count.
    pub async fn used_by(&self, media: &Media) -> Result<Vec<i64>> {
        used_by_in(&mut *self.db.acquire().await?, media.id).await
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

/// The locks of the styled files that are being made, by path.
type Making = Arc<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>>;

/// Stands for a file that is being made. Forgets it when dropped, also when
/// the request is cancelled, unless another request is waiting for it.
struct MakingGuard {
    making: Making,
    path: String,
    lock: Arc<tokio::sync::Mutex<()>>,
}

impl MakingGuard {
    fn new(making: &Making, path: &Path) -> Self {
        let path = path.to_string();
        let lock = {
            let mut map = making.lock().unwrap_or_else(|e| e.into_inner());
            map.entry(path.clone()).or_default().clone()
        };
        Self {
            making: making.clone(),
            path,
            lock,
        }
    }
}

impl Drop for MakingGuard {
    fn drop(&mut self) {
        let mut map = self.making.lock().unwrap_or_else(|e| e.into_inner());
        // The map holds one reference and this guard another.
        if map
            .get(&self.path)
            .is_some_and(|lock| Arc::strong_count(lock) == 2)
        {
            map.remove(&self.path);
        }
    }
}

/// Wraps bytes the way the store returns a file.
async fn from_bytes(bytes: Vec<u8>) -> Result<object_store::GetResult> {
    let store = object_store::memory::InMemory::new();
    let path = Path::from("file");
    store.put(&path, bytes.into()).await?;
    Ok(store.get(&path).await?)
}

/// The content that uses the file, by ID: in fields and text of current
/// versions, and in drafts.
async fn used_by_in(db: &mut PgConnection, media: EntityId) -> Result<Vec<i64>> {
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
        media.0
    )
    .fetch_all(db)
    .await?;
    Ok(ids)
}
