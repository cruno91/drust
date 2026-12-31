//! The website: HTTP routes, and the data behind each Svelte page.

mod account;
mod account_tasks;
mod accounts;
mod admin;
mod assets;
mod editorial;
mod error;
mod layout;
mod media;
mod middleware;
mod mode;
mod module;
mod module_routes;
mod node;
mod path_job;
mod redirects;
mod renderer;
mod reports;
mod search;
mod seo;
mod session;
mod setup;
mod sso;
mod taxonomy;
mod two_factor;
mod views;
mod visitor;
mod workflow;

use std::{path::Path, sync::Arc};

use axum::{
    Router,
    extract::DefaultBodyLimit,
    middleware::{from_fn, from_fn_with_state},
    routing::{get, post},
};
use drust_api::Api;
use drust_cache::Cache;
use drust_entity::Content;
use drust_extend::Modules;
use drust_layout::Layout;
use drust_mail::Mailer;
use drust_media::MediaLibrary;
use drust_views::Views;
use module_routes::Routes;
use object_store::ObjectStore;
use sqlx::PgPool;
use tower_http::{services::ServeDir, trace::TraceLayer};

pub use assets::Assets;
pub use error::{Error, Result};
pub use module::{modules, modules_with};
pub use renderer::Renderer;
pub use search::reindex_jobs;
pub use setup::setup;

const CACHED_PAGES: u64 = 10_000;

#[derive(Clone)]
pub struct App {
    db: PgPool,
    content: Arc<Content>,
    media: MediaLibrary,
    files: Arc<dyn ObjectStore>,
    views: Views,
    layout: Layout,
    pages: Cache<middleware::CachedPage>,
    assets: Arc<Assets>,
    secure_cookies: bool,
    renderer: Option<Renderer>,
    behind_proxy: bool,
    site_url: String,
    modules: Arc<Modules>,
    /// The most addresses in one sitemap file.
    sitemap_size: i64,
    secret_key: Option<Arc<drust_core::SecretKey>>,
}

impl App {
    /// `files` holds uploads. `secure_cookies` should only be off for local
    /// development over HTTP.
    pub fn new(
        db: PgPool,
        files: Arc<dyn ObjectStore>,
        assets: Assets,
        secure_cookies: bool,
    ) -> Result<Self> {
        let modules = modules(&db, files.clone())?;
        Self::with_modules(db, files, assets, secure_cookies, modules)
    }

    /// Like `new`, for a site with its own modules. `modules` come from
    /// `modules_with`.
    pub fn with_modules(
        db: PgPool,
        files: Arc<dyn ObjectStore>,
        assets: Assets,
        secure_cookies: bool,
        modules: Modules,
    ) -> Result<Self> {
        // Fails now, and not when the first visitor comes, if two pages clash.
        modules.routes()?;
        let modules = Arc::new(modules);
        let content = Arc::new(modules.content(db.clone())?);
        let views = Views::new(db.clone(), content.clone());
        let media = MediaLibrary::new(db.clone(), files.clone());
        let mut app = Self {
            layout: Layout::with_block_types(
                db.clone(),
                content.clone(),
                views.clone(),
                media.clone(),
                modules.block_types()?,
            )
            .with_themes(assets.theme_ids()),
            modules,
            media,
            files,
            views,
            content,
            pages: Cache::new(db.clone(), CACHED_PAGES),
            assets: Arc::new(assets),
            db,
            secure_cookies,
            renderer: None,
            behind_proxy: false,
            site_url: "http://localhost".to_owned(),
            sitemap_size: seo::SITEMAP_LIMIT,
            secret_key: None,
        };
        // Until `with_mail`, email is written to the log.
        app.modules = Arc::new(app.modules.as_ref().clone().with(Arc::new(
            drust_extend::mail::MailModule(Mailer::log("drust@localhost")),
        )));
        // The checks must describe the settings that are in use.
        app.update_web_module();
        Ok(app)
    }

    /// Trusts the proxy in front of the site to say where visitors are. Without
    /// a proxy, visitors could use this to pretend to be somewhere else.
    #[must_use]
    pub fn behind_proxy(mut self) -> Self {
        self.behind_proxy = true;
        self.update_web_module();
        self
    }

    /// Encrypts what the site has to read again, such as two-factor secrets.
    /// Without it, those features refuse to work.
    #[must_use]
    pub fn with_secret_key(mut self, key: drust_core::SecretKey) -> Self {
        self.secret_key = Some(Arc::new(key));
        self.update_web_module();
        self
    }

    /// Renders pages to HTML before sending them.
    #[must_use]
    pub fn with_renderer(mut self, renderer: Renderer) -> Self {
        self.renderer = Some(renderer);
        self.update_web_module();
        self
    }

    /// Splits the sitemap into files of this many addresses. Search engines
    /// accept 50,000, which is the default.
    #[must_use]
    pub fn with_sitemap_size(mut self, size: i64) -> Self {
        self.sitemap_size = size.max(1);
        self
    }

    /// The modules of the site, such as for running their scheduled tasks.
    pub fn modules(&self) -> &Modules {
        &self.modules
    }

    /// Content and views that were saved before a module added a page at their
    /// path, and are now hidden by it. Writes a warning for each. They cannot be
    /// saved again until they have another path.
    pub async fn warn_about_hidden_paths(&self) -> Result<Vec<String>> {
        let reserved = &self.content.reserved_paths;
        let aliases = sqlx::query_scalar!("SELECT alias FROM path_alias")
            .fetch_all(&self.db)
            .await?;
        let hidden: Vec<String> = aliases
            .into_iter()
            .filter(|alias| reserved.contains(alias))
            .collect();
        for alias in &hidden {
            tracing::warn!(%alias, "a page of a module hides the content or view at this path");
        }
        Ok(hidden)
    }

    /// Tells the module that checks the server about settings made after
    /// `new`.
    fn update_web_module(&mut self) {
        let module = module::WebModule {
            db: self.db.clone(),
            files: self.files.clone(),
            content: Some(self.content.clone()),
            renderer: self.renderer.clone(),
            settings: reports::Settings {
                secure_cookies: self.secure_cookies,
                behind_proxy: self.behind_proxy,
                secret_key: self.secret_key.is_some(),
            },
        };
        self.modules = Arc::new(self.modules.as_ref().clone().with(Arc::new(module)));
    }

    /// Sends email with `mailer`, and builds the links in it from `site_url`,
    /// such as `https://example.com`. Without this, email is written to the log.
    #[must_use]
    pub fn with_mail(mut self, mailer: Mailer, site_url: &str) -> Self {
        self.modules = Arc::new(
            self.modules
                .as_ref()
                .clone()
                .with(Arc::new(drust_extend::mail::MailModule(mailer))),
        );
        self.site_url = site_url.to_owned();
        self
    }

    /// `dist` is the folder with the built frontend.
    ///
    /// Fails if a page of a module has the path of a page of the site.
    pub fn router(self, dist: &Path) -> Result<Router> {
        let api = Api::new(self.db.clone(), self.content.clone(), self.media.clone())
            .with_site_url(&self.site_url)
            .router()
            .layer(from_fn_with_state(
                self.clone(),
                middleware::add_client_address,
            ));
        let routes = self.modules.routes()?;
        let router = Routes::new()
            .route("/", get(node::home))
            .route("/user/login", get(session::form).post(session::log_in))
            .route(
                "/user/login/code",
                get(two_factor::code_form).post(two_factor::check_code),
            )
            .route("/user/sso/{provider}", get(sso::sign_in))
            .route("/user/sso/{provider}/callback", get(sso::finish))
            .route("/user/logout", post(session::log_out))
            .route(
                "/user/register",
                get(accounts::register_form).post(accounts::register),
            )
            .route(
                "/user/verify/{token}",
                get(accounts::verify_form).post(accounts::verify),
            )
            .route(
                "/user/email/{token}",
                get(accounts::email_form).post(accounts::email_confirm),
            )
            .route(
                "/user/password",
                get(accounts::reset_request_form).post(accounts::reset_request),
            )
            .route(
                "/user/reset/{token}",
                get(accounts::reset_form).post(accounts::reset),
            )
            .route("/user/account", get(account::show))
            .route("/user/account/password", post(account::change_password))
            .route("/user/account/profile", post(account::change_profile))
            .route("/user/account/email", post(account::change_email))
            .route("/user/account/two-factor", get(two_factor::show))
            .route("/user/account/two-factor/start", post(two_factor::start))
            .route(
                "/user/account/two-factor/confirm",
                get(two_factor::back_to_setup).post(two_factor::confirm),
            )
            .route(
                "/user/account/two-factor/disable",
                post(two_factor::disable),
            )
            .route(
                "/user/account/two-factor/recovery",
                get(two_factor::back_to_setup).post(two_factor::new_recovery_codes),
            )
            .route("/user/account/sso/{provider}", get(sso::link))
            .route("/user/account/sso/{provider}/unlink", post(sso::unlink))
            .route("/user/account/close", post(account::close))
            .route("/user/account/tokens", post(account::create_token))
            .route(
                "/user/account/tokens/{id}/delete",
                post(account::delete_token),
            )
            .route("/node/add", get(node::choose_type))
            .route("/node/add/{type}", get(node::new).post(node::create))
            .route("/node/{id}", get(node::show))
            .route("/node/{id}/edit", get(node::edit).post(node::update))
            .route("/node/{id}/delete", post(node::delete))
            .route("/node/{id}/draft", get(node::show_draft))
            .route("/node/{id}/state", post(node::change_state))
            .route(
                "/node/{id}/schedule",
                get(editorial::page).post(editorial::schedule),
            )
            .route(
                "/node/{id}/schedule/{schedule}/cancel",
                post(editorial::cancel),
            )
            .route("/node/{id}/preview-links", post(editorial::create_link))
            .route("/node/{id}/open-preview", post(editorial::open_preview))
            .route(
                "/node/{id}/preview-links/{link}/revoke",
                post(editorial::revoke_link),
            )
            .route("/node/{id}/preview", post(editorial::preview_edit))
            .route("/node/add/{type}/preview", post(editorial::preview_new))
            .route("/node/{id}/compare", get(editorial::versions))
            .route("/preview/{token}", get(editorial::shared))
            .route("/node/{id}/history", get(node::history))
            .route("/node/{id}/history/{revision}", get(node::show_revision))
            .route("/node/{id}/history/{revision}/restore", post(node::restore))
            .route("/taxonomy/{id}", get(taxonomy::show))
            .route(
                "/admin/taxonomy",
                get(taxonomy::vocabularies).post(taxonomy::create_vocabulary),
            )
            .route(
                "/admin/taxonomy/{id}",
                get(taxonomy::terms).post(taxonomy::add_term),
            )
            .route("/admin/terms/{id}", post(taxonomy::rename_term))
            .route("/admin/terms/{id}/delete", post(taxonomy::delete_term))
            .route("/admin/views", get(views::list).post(views::save))
            .route("/admin/add-view", get(views::new))
            .route("/admin/view-preview", post(views::preview))
            .route("/admin/views/{id}", get(views::edit))
            .route("/admin/views/{id}/delete", post(views::delete))
            .route("/admin/media", get(media::library))
            .route(
                "/admin/media/items",
                get(media::items)
                    .post(media::upload)
                    .layer(DefaultBodyLimit::max(media::MAX_UPLOAD)),
            )
            .route(
                "/admin/media/styles",
                get(media::styles).post(media::create_style),
            )
            .route("/admin/media/styles/{id}", post(media::update_style))
            .route("/admin/media/styles/{id}/delete", post(media::delete_style))
            .route(
                "/admin/media/{id}/focal-point",
                post(media::set_focal_point),
            )
            .route("/admin/media/{id}", get(media::show).post(media::update))
            .route("/admin/media/{id}/delete", post(media::delete))
            .route("/admin/content-search", get(layout::search_content))
            .route("/admin/menus", get(layout::menus).post(layout::save_menu))
            .route(
                "/admin/blocks",
                get(layout::blocks).post(layout::save_blocks),
            )
            .route("/admin/site", get(layout::site).post(layout::save_site))
            .route("/admin/menus/{id}", get(layout::menu))
            .route("/admin/menus/{id}/delete", post(layout::delete_menu))
            .route("/admin/content", get(admin::content))
            .route("/admin/content/bulk", post(admin::bulk))
            .route("/admin/types/{id}/delete", post(admin::delete_type))
            .route(
                "/admin/taxonomy/{id}/delete",
                post(taxonomy::delete_vocabulary),
            )
            .route("/admin/types", get(admin::types).post(admin::create_type))
            .route(
                "/admin/permissions",
                get(admin::permissions).post(admin::set_permission),
            )
            .route(
                "/admin/types/{id}",
                get(admin::edit_type).post(admin::update_type),
            )
            .route(
                "/admin/workflows",
                get(workflow::list).post(workflow::create),
            )
            .route(
                "/admin/workflows/{id}",
                get(workflow::edit).post(workflow::update),
            )
            .route("/admin/workflows/{id}/delete", post(workflow::delete))
            .route("/admin/roles", post(admin::create_role))
            .route("/admin/roles/{id}/delete", post(admin::delete_role))
            .route("/admin/people", get(admin::people).post(admin::create_user))
            .route(
                "/admin/people/settings",
                get(admin::account_settings).post(admin::save_account_settings),
            )
            .route("/sitemap.xml", get(seo::sitemap))
            .route("/sitemap/{file}", get(seo::sitemap_file))
            .route("/robots.txt", get(seo::robots))
            .route(
                "/admin/config/redirects",
                get(redirects::list).post(redirects::create),
            )
            .route("/admin/config/redirects/delete", post(redirects::delete))
            .route("/admin/types/{id}/paths", post(admin::regenerate_paths))
            .route("/admin/people/sso", get(sso::admin).post(sso::save))
            .route("/admin/people/sso/{id}/delete", post(sso::delete))
            .route(
                "/admin/people/{id}/two-factor/reset",
                post(two_factor::reset),
            )
            .route(
                "/admin/people/{id}",
                get(admin::person).post(admin::update_user),
            )
            .route("/admin/people/{id}/delete", post(admin::delete_user))
            .route("/admin/reports/status", get(reports::status))
            .route("/admin/reports/jobs/{id}/retry", post(reports::retry_job))
            .route("/admin/reports/jobs/{id}/delete", post(reports::delete_job))
            .with_module_routes(routes)?
            .fallback(node::show_alias)
            .layer(from_fn(middleware::reject_nul))
            .layer(from_fn_with_state(self.clone(), middleware::identify))
            .layer(from_fn_with_state(self.clone(), middleware::cache_pages))
            .layer(from_fn(mode::apply_mode))
            .layer(from_fn_with_state(self.clone(), middleware::guard))
            .nest_service(drust_api::BASE_PATH, api)
            .route("/files/{name}", get(media::file))
            .route("/files/styles/{style}/{name}", get(media::styled_file))
            .nest_service("/assets", ServeDir::new(dist.join("assets")))
            .layer(
                TraceLayer::new_for_http().make_span_with(|request: &axum::http::Request<_>| {
                    // Preview links work for whoever has them: keep them out of logs.
                    let path = request.uri().path();
                    let path = if path.starts_with("/preview/") {
                        "/preview/[token]"
                    } else if path.starts_with("/api/v1/preview/") {
                        "/api/v1/preview/[token]"
                    } else {
                        path
                    };
                    tracing::debug_span!("request", method = %request.method(), path = %path)
                }),
            )
            .with_state(self);
        Ok(router)
    }
}
