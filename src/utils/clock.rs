#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Format(#[from] time::error::Format),
}

pub fn timestamp() -> Result<String, Error> {
    let format = time::macros::format_description!("[hour]:[minute]:[second]");
    let now = time::OffsetDateTime::now_utc();
    let timestamp = now.format(format)?;
    Ok(timestamp)
}
