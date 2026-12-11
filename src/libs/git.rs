use std::path;

use crate::utils::process;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("autostash conflict: resolve unmerged files and check git stash list before retrying")]
    AutostashConflict,
    #[error(transparent)]
    Process(#[from] process::Error),
}

#[tracing::instrument(skip_all)]
pub async fn dirty(project: &path::Path) -> Result<bool, Error> {
    let status = process::run(
        project,
        "git",
        &["status", "--porcelain=v1", "--untracked-files=all", "-z"],
    )
    .await?;
    let dirty = !status.is_empty();
    Ok(dirty)
}

#[tracing::instrument(skip_all)]
pub async fn head(project: &path::Path) -> Result<String, Error> {
    let head = process::text(project, "git", &["rev-parse", "HEAD"]).await?;
    let head = head.trim_end().to_owned();
    Ok(head)
}

#[tracing::instrument(skip_all)]
pub async fn short_head(project: &path::Path) -> Result<String, Error> {
    let head = process::text(project, "git", &["rev-parse", "--short", "HEAD"]).await?;
    let head = head.trim_end().to_owned();
    Ok(head)
}

#[tracing::instrument(skip_all)]
pub async fn state_path(project: &path::Path) -> Result<path::PathBuf, Error> {
    let location = process::text(
        project,
        "git",
        &[
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "git-sync-state.toml",
        ],
    )
    .await?;
    let location = location.trim_end();
    let location = path::PathBuf::from(location);
    Ok(location)
}

#[tracing::instrument(skip_all)]
pub async fn pull(project: &path::Path) -> Result<(), Error> {
    process::run(project, "git", &["pull", "--rebase", "--autostash"]).await?;
    let unmerged = process::run(project, "git", &["ls-files", "-u", "-z", "--", ":/"]).await?;
    if !unmerged.is_empty() {
        return Err(Error::AutostashConflict);
    }
    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn changes(
    project: &path::Path,
    before: &str,
    after: &str,
) -> Result<Vec<path::PathBuf>, Error> {
    let paths = process::text(
        project,
        "git",
        &[
            "diff",
            "--name-only",
            "--relative",
            "--no-renames",
            "-z",
            before,
            after,
            "--",
        ],
    )
    .await?;
    let changes = paths
        .split_terminator('\0')
        .map(path::PathBuf::from)
        .collect();
    Ok(changes)
}
