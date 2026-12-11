use std::{io, num, path};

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
    #[error("{location}\nactions[{index}].{source}", location = .location.display())]
    Action {
        index: usize,
        location: path::PathBuf,
        source: Box<Self>,
    },
    #[error("could not create git-sync.toml: {source}")]
    Create { source: io::Error },
    #[error("command: expected a nonblank shell command")]
    EmptyCommand,
    #[error("paths: expected at least one glob pattern")]
    EmptyPaths,
    #[error("paths[{index}]: expected a nonblank glob pattern")]
    EmptyPattern { index: usize },
    #[error("paths[{index}]: {source}")]
    Glob {
        index: usize,
        source: globset::Error,
    },
    #[error("paths: {source}")]
    GlobSet {
        #[from]
        source: globset::Error,
    },
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("{location}: {source}\nRun git-sync init to create an example manifest.", location = .location.display())]
    Missing {
        location: path::PathBuf,
        source: io::Error,
    },
    #[error("{location}\n{source}", location = .location.display())]
    Parse {
        location: path::PathBuf,
        source: toml::de::Error,
    },
    #[error("{location}: {source}", location = .location.display())]
    Read {
        location: path::PathBuf,
        source: io::Error,
    },
    #[error("{location}\n{field}: {source}", location = .location.display())]
    Schema {
        field: String,
        location: path::PathBuf,
        source: Box<toml::de::Error>,
    },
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
    for (index, pattern) in action.paths.iter().enumerate() {
        if pattern.trim().is_empty() {
            return Err(Error::EmptyPattern { index });
        }
        let glob = match globset::GlobBuilder::new(pattern)
            .literal_separator(true)
            .build()
        {
            Ok(glob) => glob,
            Err(source) => return Err(Error::Glob { index, source }),
        };
        builder.add(glob);
    }
    let matcher = builder.build()?;
    Ok(matcher)
}

fn validate_action(action: &Action) -> Result<(), Error> {
    if action.paths.is_empty() {
        return Err(Error::EmptyPaths);
    }
    if action.command.trim().is_empty() {
        return Err(Error::EmptyCommand);
    }
    matcher(action)?;
    Ok(())
}

fn parse(location: &path::Path, text: &str) -> Result<Manifest, Error> {
    let deserializer = match toml::Deserializer::parse(text) {
        Ok(deserializer) => deserializer,
        Err(source) => {
            return Err(Error::Parse {
                location: location.to_path_buf(),
                source,
            });
        }
    };
    let manifest: Manifest = match serde_path_to_error::deserialize(deserializer) {
        Ok(manifest) => manifest,
        Err(error) => {
            let field = match error.path().iter().next() {
                Some(_) => error.path().to_string(),
                None => "manifest".to_owned(),
            };
            let inner = error.into_inner();
            return Err(Error::Schema {
                field,
                location: location.to_path_buf(),
                source: Box::new(inner),
            });
        }
    };
    for (index, action) in manifest.actions.iter().enumerate() {
        if let Err(source) = validate_action(action) {
            return Err(Error::Action {
                index,
                location: location.to_path_buf(),
                source: Box::new(source),
            });
        }
    }
    Ok(manifest)
}

#[tracing::instrument(skip_all)]
pub async fn read(project: &path::Path) -> Result<Manifest, Error> {
    let location = project.join("git-sync.toml");
    let text = match tokio::fs::read_to_string(&location).await {
        Ok(text) => text,
        Err(source) if source.kind() == io::ErrorKind::NotFound => {
            return Err(Error::Missing { location, source });
        }
        Err(source) => return Err(Error::Read { location, source }),
    };
    parse(&location, &text)
}
