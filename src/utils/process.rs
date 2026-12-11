use std::{path, process};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Encoding(#[from] std::string::FromUtf8Error),
    #[error("{program} failed ({status}): {stdout}{stderr}")]
    Failed {
        program: String,
        status: process::ExitStatus,
        stderr: String,
        stdout: String,
    },
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

#[tracing::instrument(skip_all)]
pub async fn run(
    project: &path::Path,
    program: &str,
    arguments: &[&str],
) -> Result<Vec<u8>, Error> {
    let output = tokio::process::Command::new(program)
        .args(arguments)
        .current_dir(project)
        .kill_on_drop(true)
        .output()
        .await?;
    if !output.status.success() {
        return Err(Error::Failed {
            program: program.to_owned(),
            status: output.status,
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        });
    }
    Ok(output.stdout)
}

#[tracing::instrument(skip_all)]
pub async fn text(
    project: &path::Path,
    program: &str,
    arguments: &[&str],
) -> Result<String, Error> {
    let bytes = run(project, program, arguments).await?;
    let text = String::from_utf8(bytes)?;
    Ok(text)
}

#[tracing::instrument(skip_all)]
pub async fn shell(project: &path::Path, command: &str) -> Result<process::Output, Error> {
    let output = tokio::process::Command::new("sh")
        .args(["-c", command])
        .current_dir(project)
        .kill_on_drop(true)
        .output()
        .await?;
    Ok(output)
}
