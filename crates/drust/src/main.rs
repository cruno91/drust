//! The program with no modules but drust's own, for developing drust. A site
//! has a `main.rs` of its own: see `template/`.

fn main() -> anyhow::Result<()> {
    drust::Site::new().run()
}
