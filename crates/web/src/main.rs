use std::{
    env,
    io::stdin,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use anyhow::{Context, bail};
use object_store::{
    ObjectStore, ObjectStoreExt, aws::AmazonS3Builder, local::LocalFileSystem, memory::InMemory,
    prefix::PrefixStore,
};
use rustpal_auth::User;
use rustpal_layout::Layout;
use rustpal_mail::Mailer;
use rustpal_media::MediaLibrary;
use rustpal_transfer::{Snapshot, read_folder, write_folder};
use rustpal_views::Views;
use rustpal_web::{App, Assets, Renderer, setup};
use tokio::net::TcpListener;
use tracing_subscriber::{EnvFilter, Layer, layer::SubscriberExt, util::SubscriberInitExt};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    dotenvy::dotenv().ok();
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    // The log layer is installed before the database is connected; entries wait
    // in its queue until the writer starts.
    let (log_layer, log_writer) = rustpal_system::log_layer();
    tracing_subscriber::registry()
        .with(tracing_subscriber::fmt::layer().with_filter(filter))
        .with(log_layer.with_filter(tracing_subscriber::filter::LevelFilter::INFO))
        .init();

    let url = setting("DATABASE_URL").context("DATABASE_URL is not set")?;
    let db = rustpal_db::connect(&url).await?;

    let (stop, stopped) = tokio::sync::watch::channel(false);
    let log = tokio::spawn(log_writer.run(db.clone(), stopped));
    let result = run(&db).await;
    // Whatever happened, write what is still waiting in the log.
    stop.send_replace(true);
    drop(log.await);
    result
}

async fn run(db: &sqlx::PgPool) -> anyhow::Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => serve(db.clone()).await,
        ["setup", name] => {
            eprintln!("Password for {name}:");
            let mut password = String::new();
            stdin().read_line(&mut password)?;
            setup(db, name, password.trim_end_matches(['\r', '\n'])).await?;
            eprintln!("Created {name}.");
            Ok(())
        }
        ["reset-two-factor", name] => {
            let id = User::find_id(db, name)
                .await?
                .context("no one has this name")?;
            User::remove_two_factor(db, id).await?;
            tracing::info!(target: "audit", user = "command line", affected = id.0, "two-factor login removed");
            eprintln!("Two-factor login was removed for {name}.");
            Ok(())
        }
        ["export", folder] => export(db, Path::new(folder)).await,
        ["import", folder] => import(db, Path::new(folder), Mode::Ask).await,
        ["import", folder, "--dry-run"] => import(db, Path::new(folder), Mode::DryRun).await,
        ["import", folder, "--yes"] => import(db, Path::new(folder), Mode::Yes).await,
        _ => {
            bail!(
                "usage: rustpal [setup NAME | reset-two-factor NAME | export FOLDER | import FOLDER [--dry-run | --yes]]"
            )
        }
    }
}

async fn export(db: &sqlx::PgPool, folder: &Path) -> anyhow::Result<()> {
    let snapshot = Snapshot::take(&mut *db.acquire().await?).await?;
    if !snapshot.problems.is_empty() {
        bail!("nothing was exported:\n{}", snapshot.problems.join("\n"));
    }
    write_folder(folder, &snapshot.items)?;
    eprintln!(
        "Exported {} items to {}.",
        snapshot.items.len(),
        folder.display()
    );
    Ok(())
}

/// The modules this site adds to the ones that come with Rustpal. Add yours
/// here; see "Adding a module" in the README.
fn added_modules() -> Vec<Arc<dyn rustpal_extend::Module>> {
    vec![]
}

#[derive(PartialEq, Eq)]
enum Mode {
    DryRun,
    Ask,
    /// For scripts.
    Yes,
}

async fn import(db: &sqlx::PgPool, folder: &Path, mode: Mode) -> anyhow::Result<()> {
    let items = read_folder(folder)?;
    // Two-factor login cannot be turned on for roles on a site without it.
    let key_set = rustpal_core::SecretKey::from_env()?.is_some();
    // Importing does not touch uploads.
    let files = Arc::new(InMemory::new());
    let modules = rustpal_web::modules_with(db, files.clone(), added_modules())?;
    // Without the built frontend, any theme is accepted.
    let dist = PathBuf::from(env::var("FRONTEND_DIST").unwrap_or("frontend/dist".into()));
    let themes = Assets::load(&dist)
        .map(|assets| assets.theme_ids())
        .unwrap_or_default();
    let content = Arc::new(modules.content(db.clone())?);
    let views = Views::new(db.clone(), content.clone());
    let media = MediaLibrary::new(db.clone(), files);
    let layout = Layout::with_block_types(
        db.clone(),
        content.clone(),
        views,
        media,
        modules.block_types()?,
    )
    .with_themes(themes);

    let (report, _) =
        rustpal_transfer::import(db, &content, &layout, &modules, &items, None, key_set).await?;
    print!("{report}");
    if !report.problems.is_empty() {
        bail!("nothing was imported");
    }
    if !report.has_changes() {
        println!("The site is already the same as the files.");
        return Ok(());
    }
    if mode == Mode::DryRun {
        return Ok(());
    }
    if mode == Mode::Ask {
        eprint!("Make these changes? Type yes to continue: ");
        let mut answer = String::new();
        stdin().read_line(&mut answer)?;
        if answer.trim() != "yes" {
            bail!("nothing was imported");
        }
    }
    let confirmed = Some(&report);
    let (_, saved) =
        rustpal_transfer::import(db, &content, &layout, &modules, &items, confirmed, key_set)
            .await?;
    if !saved {
        bail!("the site changed in the meantime, so nothing was imported; try again");
    }
    tracing::info!(target: "audit", user = "command line", "configuration imported");
    println!("Imported.");
    Ok(())
}

/// A setting from the environment. An empty one counts as not set, as a
/// compose file leaves it when `.env` has no line for it.
fn setting(name: &str) -> Option<String> {
    present(env::var(name).ok())
}

fn present(value: Option<String>) -> Option<String> {
    value.filter(|value| !value.trim().is_empty())
}

/// Where uploads are kept: `STORAGE_URL=s3://bucket/prefix` for S3 or anything
/// that speaks it, otherwise the `MEDIA_DIR` folder.
fn file_storage() -> anyhow::Result<Arc<dyn ObjectStore>> {
    match setting("STORAGE_URL") {
        Some(url) => storage_at(&url),
        None => {
            let media = PathBuf::from(setting("MEDIA_DIR").unwrap_or("media".into()));
            std::fs::create_dir_all(&media).context("could not create the media folder")?;
            Ok(Arc::new(
                LocalFileSystem::new_with_prefix(&media)?.with_automatic_cleanup(true),
            ))
        }
    }
}

/// The part after `s3://` is the bucket, then an optional folder in it. The
/// credentials, region and endpoint come from the usual `AWS_*` variables.
fn storage_at(url: &str) -> anyhow::Result<Arc<dyn ObjectStore>> {
    storage_with(url, AmazonS3Builder::from_env())
}

fn storage_with(url: &str, builder: AmazonS3Builder) -> anyhow::Result<Arc<dyn ObjectStore>> {
    let Some(rest) = url.strip_prefix("s3://") else {
        bail!("STORAGE_URL must look like s3://bucket/folder");
    };
    let (bucket, prefix) = rest.split_once('/').unwrap_or((rest, ""));
    if bucket.is_empty() {
        bail!("STORAGE_URL has no bucket name: use s3://bucket/folder");
    }
    let store = builder
        .with_bucket_name(bucket)
        .build()
        .context("could not set up the file storage from STORAGE_URL")?;
    tracing::info!("uploads are kept in the bucket {bucket}");
    Ok(if prefix.trim_matches('/').is_empty() {
        Arc::new(store)
    } else {
        Arc::new(PrefixStore::new(store, prefix.trim_matches('/')))
    })
}

/// Writes and removes a small file, so that a wrong bucket, endpoint or key
/// stops the start with the reason, not the first upload with a server error.
async fn check_storage(files: &Arc<dyn ObjectStore>, remote: bool) -> anyhow::Result<()> {
    if !remote {
        return Ok(());
    }
    let location = object_store::path::Path::from(".start-check");
    let tried = async {
        files.put(&location, "ok".into()).await?;
        files.delete(&location).await
    };
    match tokio::time::timeout(Duration::from_secs(30), tried).await {
        Ok(Ok(())) => Ok(()),
        // The error names the bucket, the endpoint and the answer, never the keys.
        Ok(Err(error)) => bail!("Could not reach the bucket in STORAGE_URL: {error}"),
        Err(_) => bail!("Could not reach the bucket in STORAGE_URL: no answer in 30 seconds"),
    }
}

async fn serve(db: sqlx::PgPool) -> anyhow::Result<()> {
    let dist = PathBuf::from(setting("FRONTEND_DIST").unwrap_or("frontend/dist".into()));
    let address = setting("ADDRESS").unwrap_or("127.0.0.1:3000".into());
    let secure_cookies = setting("INSECURE_COOKIES").is_none();
    let assets = Assets::load(&dist)?;
    let files = file_storage()?;
    check_storage(&files, setting("STORAGE_URL").is_some()).await?;
    let modules = rustpal_web::modules_with(&db, files.clone(), added_modules())?;
    let mut app = App::with_modules(db.clone(), files, assets, secure_cookies, modules)?;
    if let Some(url) = setting("SSR_URL") {
        app = app.with_renderer(Renderer::new(&url)?);
    }
    let site_url = setting("SITE_URL").unwrap_or_else(|| {
        tracing::warn!("SITE_URL is not set, so links in email will only work on this computer");
        format!("http://{address}")
    });
    if setting("WEBHOOKS_ALLOW_PRIVATE").is_some_and(|value| value == "1") {
        tracing::warn!(
            "WEBHOOKS_ALLOW_PRIVATE is on, so webhooks may use http and addresses inside your network; turn it off outside development"
        );
    }
    if !matches!(rustpal_core::SecretKey::from_env(), Ok(Some(_))) {
        tracing::warn!("SECRET_KEY is not set or not valid, so webhooks are off");
    }
    if setting("SMTP_URL").is_none() {
        tracing::warn!("SMTP_URL is not set, so email is written to the log instead of sent");
    }
    if let Some(key) = rustpal_core::SecretKey::from_env()? {
        app = app.with_secret_key(key);
    }
    app = app.with_mail(Mailer::from_env()?, &site_url);
    if setting("BEHIND_PROXY").is_some() {
        app = app.behind_proxy();
    }
    app.warn_about_hidden_paths().await?;
    let modules = app.modules().clone();
    let router = app
        .router(&dist)?
        .into_make_service_with_connect_info::<SocketAddr>();

    let listener = TcpListener::bind(&address)
        .await
        .context("could not open the port")?;
    tracing::info!("listening on http://{address}");

    let (stop_work, work_stopped) = tokio::sync::watch::channel(false);
    let mut system = rustpal_system::System::new(db.clone());
    for task in modules.scheduled_tasks() {
        system.add_task(task);
    }
    for handler in modules
        .job_handlers()
        .into_iter()
        .chain(modules.content_event_handlers(&db)?)
    {
        system.register_job(handler)?;
    }
    // Needs the field types of every module, so it is not one of theirs.
    let content = Arc::new(modules.content(db.clone())?);
    for handler in rustpal_web::reindex_jobs(content, db.clone()) {
        system.register_job(handler)?;
    }
    let work = tokio::spawn(system.run(work_stopped));
    let result = axum::serve(listener, router)
        .with_graceful_shutdown(async { drop(tokio::signal::ctrl_c().await) })
        .await;
    stop_work.send_replace(true);
    drop(work.await);
    Ok(result?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use object_store::{ObjectStoreExt, PutPayload, path::Path as Location};

    #[test]
    fn storage_urls_must_name_a_bucket_on_s3() {
        let builder = AmazonS3Builder::new;
        assert!(storage_with("https://example.com/x", builder()).is_err());
        assert!(storage_with("s3:///folder", builder()).is_err());
        assert!(storage_with("s3://bucket", builder().with_region("eu-west-1")).is_ok());
    }

    #[test]
    fn empty_settings_count_as_not_set() {
        assert_eq!(present(Some(String::new())), None);
        assert_eq!(present(Some("  ".into())), None);
        assert_eq!(present(None), None);
        assert_eq!(present(Some("s3://b".into())).as_deref(), Some("s3://b"));
    }

    #[tokio::test]
    async fn a_bucket_that_cannot_be_reached_stops_the_start_with_the_reason() {
        let files = storage_with(
            "s3://nowhere",
            AmazonS3Builder::new()
                .with_endpoint("http://127.0.0.1:1")
                .with_allow_http(true)
                .with_region("us-east-1")
                .with_access_key_id("a")
                .with_secret_access_key("b")
                .with_retry(object_store::RetryConfig {
                    max_retries: 0,
                    ..Default::default()
                }),
        )
        .unwrap();
        let error = check_storage(&files, true).await.unwrap_err().to_string();
        assert!(
            error.starts_with("Could not reach the bucket in STORAGE_URL:"),
            "{error}"
        );
        assert!(!error.contains("secret"));
        // The folder needs no check.
        assert!(check_storage(&files, false).await.is_ok());
    }

    /// Needs a MinIO server: run `scripts/test-s3.sh`, which starts one.
    #[tokio::test]
    #[ignore = "needs MinIO; run scripts/test-s3.sh"]
    async fn uploads_can_be_kept_in_an_s3_bucket_under_a_folder() {
        let endpoint = env::var("TEST_S3_ENDPOINT").unwrap_or("http://127.0.0.1:59000".into());
        let builder = || {
            AmazonS3Builder::new()
                .with_endpoint(&endpoint)
                .with_allow_http(true)
                .with_region("us-east-1")
                .with_access_key_id("minioadmin")
                .with_secret_access_key("minioadmin")
        };
        let files = storage_with("s3://rustpal-test/site-a", builder()).unwrap();
        let location = Location::from("photo.png");
        files
            .put(&location, PutPayload::from_static(b"bytes"))
            .await
            .unwrap();
        assert_eq!(
            files.get(&location).await.unwrap().bytes().await.unwrap(),
            "bytes"
        );
        // The folder is part of the key, so the same bucket can hold other sites.
        let bucket = storage_with("s3://rustpal-test", builder()).unwrap();
        let stored = bucket
            .head(&Location::from("site-a/photo.png"))
            .await
            .unwrap();
        assert_eq!(stored.size, 5);
        files.delete(&location).await.unwrap();
        assert!(files.head(&location).await.is_err());
    }
}
