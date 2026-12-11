use std::path;

use crate::libs::config;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Config(#[from] config::Error),
}

#[tracing::instrument]
pub async fn run() -> Result<(), Error> {
    let project = path::Path::new(".");
    config::read(project).await?;
    Ok(())
}
