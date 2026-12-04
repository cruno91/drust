use std::{
    env,
    io::stdin,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context, bail};
use object_store::local::LocalFileSystem;
use rustpal_transfer::{Snapshot, write_folder};
use rustpal_web::{App, Assets, Renderer, setup};
use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    dotenvy::dotenv().ok();
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();

    let url = env::var("DATABASE_URL").context("DATABASE_URL is not set")?;
    let db = rustpal_db::connect(&url).await?;

    let args: Vec<_> = env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => serve(db).await,
        ["setup", name] => {
            eprintln!("Password for {name}:");
            let mut password = String::new();
            stdin().read_line(&mut password)?;
            setup(&db, name, password.trim_end_matches(['\r', '\n'])).await?;
            eprintln!("Created {name}.");
            Ok(())
        }
        ["export", folder] => export(&db, Path::new(folder)).await,
        _ => bail!("usage: rustpal [setup NAME | export FOLDER]"),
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

async fn serve(db: sqlx::PgPool) -> anyhow::Result<()> {
    let dist = PathBuf::from(env::var("FRONTEND_DIST").unwrap_or("frontend/dist".into()));
    let address = env::var("ADDRESS").unwrap_or("127.0.0.1:3000".into());
    let secure_cookies = env::var("INSECURE_COOKIES").is_err();
    let assets = Assets::load(&dist)?;
    let media = PathBuf::from(env::var("MEDIA_DIR").unwrap_or("media".into()));
    std::fs::create_dir_all(&media).context("could not create the media folder")?;
    let files = Arc::new(LocalFileSystem::new_with_prefix(&media)?);
    let mut app = App::new(db, files, assets, secure_cookies)?;
    if let Ok(url) = env::var("SSR_URL") {
        app = app.with_renderer(Renderer::new(&url)?);
    }
    if env::var("BEHIND_PROXY").is_ok() {
        app = app.behind_proxy();
    }
    let router = app
        .router(&dist)
        .into_make_service_with_connect_info::<SocketAddr>();

    let listener = TcpListener::bind(&address)
        .await
        .context("could not open the port")?;
    tracing::info!("listening on http://{address}");
    axum::serve(listener, router)
        .with_graceful_shutdown(async { drop(tokio::signal::ctrl_c().await) })
        .await?;
    Ok(())
}
