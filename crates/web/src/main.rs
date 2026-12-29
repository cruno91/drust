use std::{
    env,
    io::stdin,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context, bail};
use object_store::{local::LocalFileSystem, memory::InMemory};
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

async fn serve(db: sqlx::PgPool) -> anyhow::Result<()> {
    let dist = PathBuf::from(env::var("FRONTEND_DIST").unwrap_or("frontend/dist".into()));
    let address = env::var("ADDRESS").unwrap_or("127.0.0.1:3000".into());
    let secure_cookies = env::var("INSECURE_COOKIES").is_err();
    let assets = Assets::load(&dist)?;
    let media = PathBuf::from(env::var("MEDIA_DIR").unwrap_or("media".into()));
    std::fs::create_dir_all(&media).context("could not create the media folder")?;
    let files = Arc::new(LocalFileSystem::new_with_prefix(&media)?.with_automatic_cleanup(true));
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
    if let Some(key) = rustpal_core::SecretKey::from_env()? {
        app = app.with_secret_key(key);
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
