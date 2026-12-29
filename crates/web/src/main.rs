use std::{
    env,
    io::stdin,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context, bail};
use object_store::{
    ObjectStore, aws::AmazonS3Builder, local::LocalFileSystem, memory::InMemory,
    prefix::PrefixStore,
};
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

    let url = env::var("DATABASE_URL").context("DATABASE_URL is not set")?;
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
        ["export", folder] => export(db, Path::new(folder)).await,
        ["import", folder] => import(db, Path::new(folder), Mode::Ask).await,
        ["import", folder, "--dry-run"] => import(db, Path::new(folder), Mode::DryRun).await,
        ["import", folder, "--yes"] => import(db, Path::new(folder), Mode::Yes).await,
        _ => {
            bail!("usage: rustpal [setup NAME | export FOLDER | import FOLDER [--dry-run | --yes]]")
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
    // Importing does not touch uploads.
    let files = Arc::new(InMemory::new());
    let modules = rustpal_web::modules_with(db, files.clone(), added_modules())?;
    let content = Arc::new(modules.content(db.clone())?);
    let views = Views::new(db.clone(), content.clone());
    let media = MediaLibrary::new(db.clone(), files);
    let layout = Layout::with_block_types(
        db.clone(),
        content.clone(),
        views,
        media,
        modules.block_types()?,
    );

    let (report, _) =
        rustpal_transfer::import(db, &content, &layout, &modules, &items, None).await?;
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
        rustpal_transfer::import(db, &content, &layout, &modules, &items, confirmed).await?;
    if !saved {
        bail!("the site changed in the meantime, so nothing was imported; try again");
    }
    tracing::info!(target: "audit", user = "command line", "configuration imported");
    println!("Imported.");
    Ok(())
}

/// Where uploads are kept: `STORAGE_URL=s3://bucket/prefix` for S3 or anything
/// that speaks it, otherwise the `MEDIA_DIR` folder.
fn file_storage() -> anyhow::Result<Arc<dyn ObjectStore>> {
    match env::var("STORAGE_URL") {
        Ok(url) => storage_at(&url),
        Err(_) => {
            let media = PathBuf::from(env::var("MEDIA_DIR").unwrap_or("media".into()));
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

async fn serve(db: sqlx::PgPool) -> anyhow::Result<()> {
    let dist = PathBuf::from(env::var("FRONTEND_DIST").unwrap_or("frontend/dist".into()));
    let address = env::var("ADDRESS").unwrap_or("127.0.0.1:3000".into());
    let secure_cookies = env::var("INSECURE_COOKIES").is_err();
    let assets = Assets::load(&dist)?;
    let files = file_storage()?;
    let modules = rustpal_web::modules_with(&db, files.clone(), added_modules())?;
    let mut app = App::with_modules(db.clone(), files, assets, secure_cookies, modules)?;
    if let Ok(url) = env::var("SSR_URL") {
        app = app.with_renderer(Renderer::new(&url)?);
    }
    let site_url = env::var("SITE_URL").unwrap_or_else(|_| {
        tracing::warn!("SITE_URL is not set, so links in email will only work on this computer");
        format!("http://{address}")
    });
    if env::var("SMTP_URL").is_err() {
        tracing::warn!("SMTP_URL is not set, so email is written to the log instead of sent");
    }
    app = app.with_mail(Mailer::from_env()?, &site_url);
    if env::var("BEHIND_PROXY").is_ok() {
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
    for handler in modules.job_handlers() {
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
