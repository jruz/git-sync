use std::{num, path};

use tokio::io::AsyncWriteExt as _;

#[derive(Debug, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub actions: Vec<Action>,
    pub interval_seconds: num::NonZeroU64,
}

#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Action {
    pub command: String,
    pub paths: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("could not create git-sync.toml: {source}")]
    Create { source: std::io::Error },
    #[error("actions require nonempty paths and commands")]
    EmptyAction,
    #[error(transparent)]
    Glob(#[from] globset::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Parse(#[from] toml::de::Error),
}

#[tracing::instrument(skip_all)]
pub async fn create(project: &path::Path, example: &str) -> Result<(), Error> {
    let location = project.join("git-sync.toml");
    let mut file = match tokio::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(location)
        .await
    {
        Ok(file) => file,
        Err(source) => return Err(Error::Create { source }),
    };
    let bytes = example.as_bytes();
    file.write_all(bytes).await?;
    file.flush().await?;
    Ok(())
}

pub fn matcher(action: &Action) -> Result<globset::GlobSet, Error> {
    let mut builder = globset::GlobSetBuilder::new();
    for pattern in &action.paths {
        let glob = globset::GlobBuilder::new(pattern)
            .literal_separator(true)
            .build()?;
        builder.add(glob);
    }
    let matcher = builder.build()?;
    Ok(matcher)
}

#[tracing::instrument(skip_all)]
pub async fn read(project: &path::Path) -> Result<Manifest, Error> {
    let location = project.join("git-sync.toml");
    let text = tokio::fs::read_to_string(location).await?;
    let manifest: Manifest = toml::from_str(&text)?;
    for action in &manifest.actions {
        if action.paths.is_empty() || action.command.trim().is_empty() {
            return Err(Error::EmptyAction);
        }
        matcher(action)?;
    }
    Ok(manifest)
}
