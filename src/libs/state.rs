use std::{io, path};

#[derive(Debug, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct State<T> {
    pub pending: Vec<T>,
    pub project: path::PathBuf,
    pub pulling: bool,
    pub revision: String,
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("another synchronization is running")]
    Lock(#[from] std::fs::TryLockError),
    #[error(transparent)]
    Parse(#[from] toml::de::Error),
    #[error(transparent)]
    Serialize(#[from] toml::ser::Error),
}

#[tracing::instrument(skip_all)]
pub async fn lock(location: &path::Path) -> Result<std::fs::File, Error> {
    let location = location.with_extension("lock");
    let file = tokio::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(location)
        .await?
        .into_std()
        .await;
    file.try_lock()?;
    Ok(file)
}

#[tracing::instrument(skip_all)]
pub async fn read<T>(location: &path::Path) -> Result<Option<State<T>>, Error>
where
    T: serde::de::DeserializeOwned,
{
    if !tokio::fs::try_exists(location).await? {
        return Ok(None);
    }
    let text = tokio::fs::read_to_string(location).await?;
    let state = toml::from_str(&text)?;
    let loaded = Some(state);
    Ok(loaded)
}

#[tracing::instrument(skip_all)]
pub async fn save<T>(location: &path::Path, state: &State<T>) -> Result<(), Error>
where
    T: serde::Serialize + Sync,
{
    let text = toml::to_string(state)?;
    let temporary = location.with_extension("tmp");
    tokio::fs::write(&temporary, text).await?;
    tokio::fs::rename(temporary, location).await?;
    Ok(())
}
