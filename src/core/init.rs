use std::path;

use crate::libs::config;

const JAVASCRIPT_MANIFEST: &str = r#"interval_seconds = 600

[[actions]]
paths = ["package.json", "pnpm-lock.yaml", "pnpm-workspace.yaml"]
command = "pnpm install --frozen-lockfile"

[[actions]]
paths = ["src/**", "public/**", "package.json", "pnpm-lock.yaml", "pnpm-workspace.yaml"]
command = "pnpm run build"
"#;

const RUST_MANIFEST: &str = r#"interval_seconds = 600

[[actions]]
paths = ["Cargo.toml", "Cargo.lock", "src/**", "build.rs"]
command = "cargo install --path ."
"#;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Config(#[from] config::Error),
}

#[tracing::instrument]
pub async fn run(js: bool) -> Result<(), Error> {
    let example = if js {
        JAVASCRIPT_MANIFEST
    } else {
        RUST_MANIFEST
    };
    let project = path::Path::new(".");
    config::create(project, example).await?;
    Ok(())
}
