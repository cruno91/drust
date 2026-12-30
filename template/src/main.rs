//! The site: drust, with the site's modules and pages.

fn main() -> anyhow::Result<()> {
    drust::Site::new()
        .module(hello::Hello)
        // Pages here replace drust's pages of the same name.
        .pages(concat!(env!("CARGO_MANIFEST_DIR"), "/frontend/pages"))
        .run()
}
