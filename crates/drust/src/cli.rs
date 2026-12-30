use std::{
    env,
    io::stdin,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use anyhow::{Context, bail};
use drust_auth::User;
use drust_extend::UpdateError;
use drust_layout::Layout;
use drust_mail::Mailer;
use drust_media::MediaLibrary;
use drust_transfer::{Snapshot, read_folder, write_folder};
use drust_upgrade::{ConfigCheck, ConfigStage, Options, Upgrade};
use drust_views::Views;
use drust_web::{App, Assets, Renderer, setup};

use crate::Site;
use object_store::{
    ObjectStore, ObjectStoreExt, aws::AmazonS3Builder, local::LocalFileSystem, memory::InMemory,
    prefix::PrefixStore,
};
use tokio::net::TcpListener;
use tracing_subscriber::{EnvFilter, Layer, layer::SubscriberExt, util::SubscriberInitExt};

/// Runs the command in the program's arguments for `site`.
pub(crate) async fn main(site: Site) -> anyhow::Result<()> {
    dotenvy::dotenv().ok();
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    // The log layer is installed before the database is ready; entries wait
    // in its queue until the writer starts.
    let (log_layer, log_writer) = drust_system::log_layer();
    tracing_subscriber::registry()
        .with(tracing_subscriber::fmt::layer().with_filter(filter))
        .with(log_layer.with_filter(tracing_subscriber::filter::LevelFilter::INFO))
        .init();

    let args: Vec<_> = env::args().skip(1).collect();
    let command = Command::parse(&args.iter().map(String::as_str).collect::<Vec<_>>())?;
    // These need no database.
    match &command {
        Command::Version => {
            println!("drust {}", crate::VERSION);
            return Ok(());
        }
        Command::Frontend(folder) => {
            crate::frontend::gather(&site, folder)?;
            eprintln!(
                "The frontend is in {}. Build it there with npm.",
                folder.display()
            );
            return Ok(());
        }
        _ => {}
    }
    let url = setting("DATABASE_URL").context("DATABASE_URL is not set")?;
    let db = drust_db::connect(&url).await?;

    // The upgrade comes first, so that the log has its table when it starts.
    let prepared = prepare(&site, &db, &command).await;
    let (stop, stopped) = tokio::sync::watch::channel(false);
    let log = tokio::spawn(log_writer.run(db.clone(), stopped));
    let result = match prepared {
        Ok(()) => run(&site, &db, command).await,
        Err(error) => Err(error),
    };
    // Whatever happened, write what is still waiting in the log.
    stop.send_replace(true);
    drop(log.await);
    result
}

const USAGE: &str = "usage: drust [setup NAME | --version | frontend FOLDER | upgrade [--dry-run] [--config FOLDER] [--forget MODULE]... \
    | updates | cache-clear | reset-two-factor NAME | export FOLDER | import FOLDER [--dry-run | --yes]]";

enum Command {
    Serve,
    Version,
    Frontend(PathBuf),
    Setup(String),
    Upgrade(UpgradeArgs),
    Updates,
    CacheClear,
    ResetTwoFactor(String),
    Export(PathBuf),
    Import(PathBuf, Mode),
}

#[derive(Debug, Default, PartialEq, Eq)]
struct UpgradeArgs {
    dry_run: bool,
    config: Option<PathBuf>,
    forget: Vec<String>,
}

impl Command {
    fn parse(args: &[&str]) -> anyhow::Result<Self> {
        Ok(match args {
            [] => Self::Serve,
            ["--version"] => Self::Version,
            ["frontend", folder] => Self::Frontend(folder.into()),
            ["setup", name] => Self::Setup((*name).to_owned()),
            ["upgrade", rest @ ..] => Self::Upgrade(UpgradeArgs::parse(rest)?),
            ["updates"] => Self::Updates,
            ["cache-clear"] => Self::CacheClear,
            ["reset-two-factor", name] => Self::ResetTwoFactor((*name).to_owned()),
            ["export", folder] => Self::Export(folder.into()),
            ["import", folder] => Self::Import(folder.into(), Mode::Ask),
            ["import", folder, "--dry-run"] => Self::Import(folder.into(), Mode::DryRun),
            ["import", folder, "--yes"] => Self::Import(folder.into(), Mode::Yes),
            _ => bail!(USAGE),
        })
    }
}

impl UpgradeArgs {
    fn parse(mut rest: &[&str]) -> anyhow::Result<Self> {
        let mut args = Self::default();
        loop {
            rest = match rest {
                [] => break,
                ["--dry-run", more @ ..] => {
                    args.dry_run = true;
                    more
                }
                ["--config", folder, more @ ..] if args.config.is_none() => {
                    args.config = Some(folder.into());
                    more
                }
                ["--forget", module, more @ ..] => {
                    args.forget.push((*module).to_owned());
                    more
                }
                _ => bail!(USAGE),
            };
        }
        if args.config.is_none() {
            args.config = setting("CONFIG_DIR").map(PathBuf::from);
        }
        Ok(args)
    }
}

/// The modules of this site, as the server has them.
fn site_modules(
    site: &Site,
    db: &sqlx::PgPool,
    files: Arc<dyn ObjectStore>,
) -> anyhow::Result<drust_extend::Modules> {
    Ok(drust_web::modules_with(db, files, site.modules.clone())?)
}

fn upgrade_of(
    site: &Site,
    db: &sqlx::PgPool,
    files: Arc<dyn ObjectStore>,
) -> anyhow::Result<Upgrade> {
    Ok(Upgrade::new(
        db.clone(),
        site_modules(site, db, files)?,
        crate::VERSION,
    ))
}

/// Brings the database up to date, or refuses to go on while it is not.
async fn prepare(site: &Site, db: &sqlx::PgPool, command: &Command) -> anyhow::Result<()> {
    // Commands that only read the plan, or that do the upgrade, need no files.
    let memory = || -> Arc<dyn ObjectStore> { Arc::new(InMemory::new()) };
    match command {
        Command::Upgrade(args) => upgrade(site, db, args).await,
        Command::Updates => {
            print!("{}", upgrade_of(site, db, memory())?.plan(&[]).await?);
            Ok(())
        }
        // A new site starts with setup, so it always upgrades.
        Command::Setup(_) => upgrade_on_start(site, db).await,
        Command::Serve if setting("AUTO_UPGRADE").is_none_or(|value| value != "off") => {
            upgrade_on_start(site, db).await
        }
        _ => {
            let plan = upgrade_of(site, db, memory())?.plan(&[]).await?;
            if !plan.problems.is_empty() || !plan.is_empty() {
                bail!(
                    "the database is not up to date with this program, so run drust upgrade first:\n{plan}"
                );
            }
            Ok(())
        }
    }
}

/// What `serve` and `setup` do first: everything but the setup import.
async fn upgrade_on_start(site: &Site, db: &sqlx::PgPool) -> anyhow::Result<()> {
    let report = upgrade_of(site, db, file_storage()?)?
        .run(Options::default())
        .await?;
    for step in &report.steps {
        tracing::info!("upgrade: {} ({} ms)", step.step, step.millis);
    }
    Ok(())
}

async fn upgrade(site: &Site, db: &sqlx::PgPool, args: &UpgradeArgs) -> anyhow::Result<()> {
    let upgrade = upgrade_of(site, db, file_storage()?)?;
    let plan = upgrade.plan(&args.forget).await?;
    print!("{plan}");
    if !plan.problems.is_empty() {
        bail!("nothing was upgraded");
    }
    let config = match &args.config {
        Some(folder) => Some(SetupFiles::read(site, db, folder)?),
        None => None,
    };
    if args.dry_run {
        if let Some(config) = &config {
            if plan.changes_schema() {
                println!(
                    "The setup will be compared with the files after the database is updated."
                );
            } else {
                print_config(&config.compare().await?);
            }
        }
        return Ok(());
    }
    let report = upgrade
        .run(Options {
            config: config.as_ref().map(|config| config as &dyn ConfigStage),
            forget: args.forget.clone(),
            always_clear_caches: true,
        })
        .await?;
    if let Some(check) = &report.config {
        print_config(check);
    }
    for step in &report.steps {
        println!("Done: {} ({} ms)", step.step, step.millis);
    }
    println!("Upgraded.");
    Ok(())
}

fn print_config(check: &ConfigCheck) {
    if check.changes {
        print!("{}", check.summary);
    } else {
        println!("The setup is already the same as the files.");
    }
}

async fn run(site: &Site, db: &sqlx::PgPool, command: Command) -> anyhow::Result<()> {
    match command {
        Command::Serve => serve(site, db.clone()).await,
        // Done by `prepare`.
        Command::Upgrade(_) | Command::Updates | Command::Version | Command::Frontend(_) => Ok(()),
        Command::Setup(name) => {
            eprintln!("Password for {name}:");
            let mut password = String::new();
            stdin().read_line(&mut password)?;
            setup(db, &name, password.trim_end_matches(['\r', '\n'])).await?;
            eprintln!("Created {name}.");
            Ok(())
        }
        Command::CacheClear => {
            drust_cache::invalidate_all(&mut *db.acquire().await?).await?;
            tracing::info!(target: "audit", user = "command line", "every cache emptied");
            eprintln!("Every cache was emptied.");
            Ok(())
        }
        Command::ResetTwoFactor(name) => {
            let id = User::find_id(db, &name)
                .await?
                .context("no one has this name")?;
            User::remove_two_factor(db, id).await?;
            tracing::info!(target: "audit", user = "command line", affected = id.0, "two-factor login removed");
            eprintln!("Two-factor login was removed for {name}.");
            Ok(())
        }
        Command::Export(folder) => export(db, &folder).await,
        Command::Import(folder, mode) => import(site, db, &folder, mode).await,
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

#[derive(PartialEq, Eq)]
enum Mode {
    DryRun,
    Ask,
    /// For scripts.
    Yes,
}

/// Setup files, and everything importing them needs.
struct SetupFiles {
    db: sqlx::PgPool,
    items: drust_transfer::Items,
    content: Arc<drust_entity::Content>,
    layout: Layout,
    modules: drust_extend::Modules,
    key_set: bool,
}

impl SetupFiles {
    fn read(site: &Site, db: &sqlx::PgPool, folder: &Path) -> anyhow::Result<Self> {
        let items = read_folder(folder)?;
        // Importing makes the site match the files, so no files would delete
        // the whole setup: a folder that was never exported to, most likely.
        if items.is_empty() {
            bail!(
                "{} has no exported setup in it, so nothing was imported; fill it with drust export",
                folder.display()
            );
        }
        // Two-factor login cannot be turned on for roles on a site without it.
        let key_set = drust_core::SecretKey::from_env()?.is_some();
        // Importing does not touch uploads.
        let files = Arc::new(InMemory::new());
        let modules = site_modules(site, db, files.clone())?;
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
        Ok(Self {
            db: db.clone(),
            items,
            content,
            layout,
            modules,
            key_set,
        })
    }

    async fn import(
        &self,
        confirmed: Option<&drust_transfer::Report>,
    ) -> drust_transfer::Result<(drust_transfer::Report, bool)> {
        drust_transfer::import(
            &self.db,
            &self.content,
            &self.layout,
            &self.modules,
            &self.items,
            confirmed,
            self.key_set,
        )
        .await
    }
}

#[async_trait::async_trait]
impl ConfigStage for SetupFiles {
    async fn compare(&self) -> Result<ConfigCheck, UpdateError> {
        let (report, _) = self.import(None).await.map_err(import_failed)?;
        Ok(ConfigCheck {
            summary: report.to_string(),
            problems: report.problems.clone(),
            changes: report.has_changes(),
        })
    }

    async fn apply(&self) -> Result<(), UpdateError> {
        let (report, _) = self.import(None).await.map_err(import_failed)?;
        let (_, saved) = self.import(Some(&report)).await.map_err(import_failed)?;
        if !saved {
            return Err(UpdateError::Failed(
                "the site changed while the setup was imported".into(),
            ));
        }
        tracing::info!(target: "audit", user = "command line", "configuration imported");
        Ok(())
    }
}

fn import_failed(error: drust_transfer::Error) -> UpdateError {
    UpdateError::Failed(drust_system::describe(&error))
}

async fn import(site: &Site, db: &sqlx::PgPool, folder: &Path, mode: Mode) -> anyhow::Result<()> {
    let files = SetupFiles::read(site, db, folder)?;
    let (report, _) = files.import(None).await?;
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
    let (_, saved) = files.import(Some(&report)).await?;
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

async fn serve(site: &Site, db: sqlx::PgPool) -> anyhow::Result<()> {
    let dist = PathBuf::from(setting("FRONTEND_DIST").unwrap_or("frontend/dist".into()));
    let address = setting("ADDRESS").unwrap_or("127.0.0.1:3000".into());
    let secure_cookies = setting("INSECURE_COOKIES").is_none();
    let assets = Assets::load(&dist)?;
    let files = file_storage()?;
    check_storage(&files, setting("STORAGE_URL").is_some()).await?;
    let modules = site_modules(site, &db, files.clone())?;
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
    if !matches!(drust_core::SecretKey::from_env(), Ok(Some(_))) {
        tracing::warn!("SECRET_KEY is not set or not valid, so webhooks are off");
    }
    if setting("SMTP_URL").is_none() {
        tracing::warn!("SMTP_URL is not set, so email is written to the log instead of sent");
    }
    if let Some(key) = drust_core::SecretKey::from_env()? {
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
    let mut system = drust_system::System::new(db.clone());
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
    for handler in drust_web::reindex_jobs(content, db.clone()) {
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
    fn upgrade_options_can_come_in_any_order() {
        let args = UpgradeArgs::parse(&[
            "--forget",
            "a",
            "--config",
            "cfg",
            "--dry-run",
            "--forget",
            "b",
        ])
        .unwrap();
        assert_eq!(
            args,
            UpgradeArgs {
                dry_run: true,
                config: Some("cfg".into()),
                forget: vec!["a".into(), "b".into()],
            }
        );
        assert!(UpgradeArgs::parse(&["--config", "a", "--config", "b"]).is_err());
        assert!(UpgradeArgs::parse(&["--config"]).is_err());
        assert!(UpgradeArgs::parse(&["--yes"]).is_err());
        assert!(Command::parse(&["upgrades"]).is_err());
        assert!(matches!(Command::parse(&[]), Ok(Command::Serve)));
        assert!(matches!(
            Command::parse(&["cache-clear"]),
            Ok(Command::CacheClear)
        ));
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
        let files = storage_with("s3://drust-test/site-a", builder()).unwrap();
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
        let bucket = storage_with("s3://drust-test", builder()).unwrap();
        let stored = bucket
            .head(&Location::from("site-a/photo.png"))
            .await
            .unwrap();
        assert_eq!(stored.size, 5);
        files.delete(&location).await.unwrap();
        assert!(files.head(&location).await.is_err());
    }
}
