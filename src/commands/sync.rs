use std::process;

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
    #[error("interrupted")]
    Interrupted,
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Sync(#[from] sync::Error),
}

async fn header(prefix: &str, description: &str) -> Result<(), Error> {
    let timestamp = clock::timestamp()?;
    let text = format!("{prefix}{timestamp}  {description}\n");
    write_stdout(&text).await
}

async fn write_stdout(text: &str) -> Result<(), Error> {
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
        let text = format!("       \u{2713} {command}\n");
        let mut stdout = io::stdout();
        let bytes = text.as_bytes();
        stdout.write_all(bytes).await?;
        stdout.flush().await?;
    } else {
        let status = exit_status(output.status);
        let text = format!("       \u{2717} {command} \u{b7} {status}\n\n");
        let bytes = text.as_bytes();
        let mut stderr = io::stderr();
        stderr.write_all(bytes).await?;
        stderr.write_all(&output.stdout).await?;
        stderr.write_all(&output.stderr).await?;
        stderr.write_all(b"\n").await?;
        stderr.flush().await?;
    }
    Ok(())
}

async fn report(mut events: mpsc::UnboundedReceiver<types::Event>) -> Result<(), Error> {
    let mut prefix = "";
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
                prefix = "";
                let mut stdout = io::stdout();
                stdout.write_all(b"\n").await?;
                stdout.flush().await?;
            }
            types::Event::Interval(seconds) => {
                let interval = if seconds.is_multiple_of(60) {
                    let minutes = seconds.div_euclid(60);
                    format!("{minutes}m")
                } else {
                    format!("{seconds}s")
                };
                header(
                    "",
                    &format!("git-sync running · interval: {interval} · Ctrl+C to stop"),
                )
                .await?;
                prefix = "\n";
            }
            types::Event::UpToDate => {
                write_stdout("       \u{2713} up to date\n\n").await?;
                prefix = "";
            }
            types::Event::Resuming(revision) => {
                header(prefix, &format!("resuming at {revision}")).await?;
            }
            types::Event::Updated(revision) => {
                header(prefix, &format!("\u{2193} {revision}")).await?;
            }
        }
    }
    Ok(())
}

async fn interrupt() -> Result<(), Error> {
    #[cfg(unix)]
    {
        use tokio::signal::unix;
        let kind = unix::SignalKind::terminate();
        let mut terminate = unix::signal(kind)?;
        tokio::select! {
            result = tokio::signal::ctrl_c() => result?,
            _ = terminate.recv() => (),
        }
    }
    #[cfg(not(unix))]
    tokio::signal::ctrl_c().await?;
    Err(Error::Interrupted)
}

async fn synchronize(once: bool) -> Result<(), Error> {
    let (sender, receiver) = mpsc::unbounded_channel();
    let (result, reporting) = tokio::join!(sync::run(sender, once), report(receiver));
    reporting?;
    result?;
    Ok(())
}

#[tracing::instrument(skip_all)]
pub async fn run(once: bool) -> Output {
    let result = tokio::select! {
        biased;
        signal = interrupt() => signal,
        outcome = synchronize(once) => outcome,
    };
    match result {
        Ok(()) => Output {
            success: true,
            text: String::new(),
        },
        Err(error) => {
            let text = match error {
                Error::Sync(sync::Error::ActionFailed) => format!("Sync stopped. {error}\n"),
                Error::Interrupted => format!("Sync stopped: {error}.\n"),
                Error::Clock(_) | Error::Io(_) | Error::Sync(_) => {
                    format!("synchronization failed: {error}\n\nSync stopped.\n")
                }
            };
            Output {
                success: false,
                text,
            }
        }
    }
}
