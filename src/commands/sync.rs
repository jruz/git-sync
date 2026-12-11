use std::{ops, process, time};

use tokio::{io, sync::mpsc};

use tokio::io::AsyncWriteExt as _;

use crate::{
    core::{sync, types},
    utils::{clock, output::Output},
};

#[derive(Debug, thiserror::Error)]
enum Error {
    #[error(transparent)]
    Clock(#[from] clock::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Join(#[from] tokio::task::JoinError),
    #[error(transparent)]
    Sync(#[from] sync::Error),
}

async fn header(revision: &str, description: &str) -> Result<(), Error> {
    let timestamp = clock::timestamp()?;
    let text = format!("{timestamp}  {description} {revision}\n");
    let mut stdout = io::stdout();
    let bytes = text.as_bytes();
    stdout.write_all(bytes).await?;
    stdout.flush().await?;
    Ok(())
}

fn exit_status(status: process::ExitStatus) -> String {
    match status.code() {
        Some(code) => format!("exit {code}"),
        None => status.to_string(),
    }
}

async fn action(command: &str, output: process::Output) -> Result<(), Error> {
    if output.status.success() {
        let text = format!("          \u{2713} {command}\n");
        let mut stdout = io::stdout();
        let bytes = text.as_bytes();
        stdout.write_all(bytes).await?;
        stdout.flush().await?;
    } else {
        let status = exit_status(output.status);
        let text = format!("          \u{2717} {command} \u{b7} {status}\n\n");
        let bytes = text.as_bytes();
        let mut stderr = io::stderr();
        stderr.write_all(bytes).await?;
        stderr.write_all(&output.stdout).await?;
        stderr.write_all(&output.stderr).await?;
        stderr.write_all(b"\nSync stopped.\n").await?;
        stderr.flush().await?;
    }
    Ok(())
}

async fn report(mut events: mpsc::UnboundedReceiver<types::Event>) -> Result<(), Error> {
    while let Some(event) = events.recv().await {
        match event {
            types::Event::ActionFinished { command, output } => action(&command, output).await?,
            types::Event::Dirty => {
                let mut stderr = io::stderr();
                stderr
                    .write_all(b"warning: dirty worktree; continuing with rebase and autostash\n\n")
                    .await?;
                stderr.flush().await?;
            }
            types::Event::Finished => {
                let mut stdout = io::stdout();
                stdout.write_all(b"\n").await?;
                stdout.flush().await?;
            }
            types::Event::Resuming(revision) => header(&revision, "resuming at").await?,
            types::Event::Updated(revision) => header(&revision, "updated to").await?,
        }
    }
    Ok(())
}

async fn synchronize() -> Result<ops::ControlFlow<(), time::Duration>, Error> {
    let (sender, receiver) = mpsc::unbounded_channel();
    let reporter = report(receiver);
    let reporting = tokio::spawn(reporter);
    let result = sync::run(sender).await;
    reporting.await??;
    let outcome = result?;
    Ok(outcome)
}

#[tracing::instrument(skip_all)]
pub async fn run() -> Output {
    match synchronize().await {
        Ok(ops::ControlFlow::Continue(_)) => Output {
            success: true,
            text: String::new(),
        },
        Ok(ops::ControlFlow::Break(())) => Output {
            success: false,
            text: String::new(),
        },
        Err(error) => Output {
            success: false,
            text: format!("synchronization failed: {error}\n\nSync stopped.\n"),
        },
    }
}
