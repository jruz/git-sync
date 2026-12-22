use std::{path, time};

use tokio::sync::mpsc;

use crate::{
    core::types,
    libs::{config, git, state},
    utils::{process, terminal},
};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Restart git-sync to retry the failed action.")]
    ActionFailed,
    #[error(transparent)]
    Config(#[from] config::Error),
    #[error(transparent)]
    Git(#[from] git::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Process(#[from] process::Error),
    #[error("pending synchronization belongs to {project:?}; run git-sync from that folder")]
    ProjectContext { project: path::PathBuf },
    #[error(transparent)]
    Reporting(#[from] mpsc::error::SendError<types::Event>),
    #[error(transparent)]
    State(#[from] state::Error),
    #[error(transparent)]
    Terminal(#[from] terminal::Error),
}

fn pending_actions(
    pending: Vec<config::Action>,
    actions: Vec<config::Action>,
    changes: &[path::PathBuf],
) -> Result<Vec<config::Action>, Error> {
    let mut selected = Vec::new();
    for action in actions {
        let matcher = config::matcher(&action)?;
        if changes.iter().any(|path| matcher.is_match(path)) && !pending.contains(&action) {
            selected.push(action);
        }
    }
    let queued = pending.into_iter().chain(selected).collect();
    Ok(queued)
}

async fn baseline(
    project: &path::Path,
    location: &path::Path,
) -> Result<state::State<config::Action>, Error> {
    let previous: Option<state::State<config::Action>> = state::read(location).await?;
    let pending = match previous {
        Some(state) if state.project != project && (state.pulling || !state.pending.is_empty()) => {
            return Err(Error::ProjectContext {
                project: state.project,
            });
        }
        Some(state) if state.project == project && state.pulling => return Ok(state),
        Some(state) => state.pending,
        None => Vec::new(),
    };
    let initial = state::State {
        revision: git::head(project).await?,
        project: project.to_path_buf(),
        pulling: true,
        pending,
    };
    state::save(location, &initial).await?;
    Ok(initial)
}

async fn pull(
    project: &path::Path,
    location: &path::Path,
    before: state::State<config::Action>,
) -> Result<state::State<config::Action>, Error> {
    match git::pull(project).await {
        Ok(()) => Ok(before),
        Err(error) => {
            let current = git::head(project).await?;
            if current == before.revision {
                let paused = state::State {
                    pulling: false,
                    ..before
                };
                state::save(location, &paused).await?;
            }
            let failure = Error::Git(error);
            Err(failure)
        }
    }
}

async fn execute(
    project: &path::Path,
    location: &path::Path,
    current: state::State<config::Action>,
    events: &mpsc::UnboundedSender<types::Event>,
) -> Result<(), Error> {
    let mut remaining = current;
    while let Some(action) = remaining.pending.first() {
        let command = action.command.clone();
        let started = types::Event::ActionStarted(command);
        events.send(started)?;
        let output = process::shell(project, &action.command).await?;
        let success = output.status.success();
        let event = types::Event::ActionFinished {
            command: action.command.clone(),
            output,
        };
        events.send(event)?;
        if !success {
            return Err(Error::ActionFailed);
        }
        remaining.pending.remove(0);
        state::save(location, &remaining).await?;
    }
    Ok(())
}

async fn sync_requested(delay: time::Duration) -> Result<bool, Error> {
    let Some(mode) = terminal::capture()? else {
        tokio::time::sleep(delay).await;
        return Ok(false);
    };
    terminal::listen(&mode)?;
    let requested = tokio::select! {
        () = tokio::time::sleep(delay) => false,
        result = terminal::pressed(b's') => {
            result?;
            true
        }
    };
    terminal::restore(&mode)?;
    Ok(requested)
}

#[tracing::instrument(skip_all)]
pub async fn run(events: mpsc::UnboundedSender<types::Event>, once: bool) -> Result<(), Error> {
    let project = tokio::fs::canonicalize(".").await?;
    let mut seconds = config::read(&project).await?.interval_seconds.get();
    if !once {
        let event = types::Event::Interval(seconds);
        events.send(event)?;
    }
    let mut attended = !once;
    loop {
        let next = cycle(&project, &events, attended).await?;
        if once {
            break;
        }
        if next != seconds {
            let event = types::Event::Interval(next);
            events.send(event)?;
            seconds = next;
        }
        let delay = time::Duration::from_secs(seconds);
        attended = sync_requested(delay).await?;
        if attended {
            events.send(types::Event::Requested)?;
        }
        config::read(&project).await?;
    }
    Ok(())
}

async fn cycle(
    project: &path::Path,
    events: &mpsc::UnboundedSender<types::Event>,
    attended: bool,
) -> Result<u64, Error> {
    if attended {
        events.send(types::Event::Checking)?;
    }
    let location = git::state_path(project).await?;
    let lock = state::lock(&location).await?;
    let before = baseline(project, &location).await?;
    let before = pull(project, &location, before).await?;
    let revision = git::head(project).await?;
    let manifest = config::read(project).await?;
    let changes = git::changes(project, &before.revision, &revision).await?;
    let pending = pending_actions(before.pending, manifest.actions, &changes)?;
    let updated_head = before.revision != revision;
    let has_actions = !pending.is_empty();
    let updated = state::State {
        revision,
        project: before.project,
        pulling: false,
        pending,
    };
    state::save(&location, &updated).await?;
    if attended && !updated_head && !has_actions {
        events.send(types::Event::UpToDate)?;
    }
    if updated_head || has_actions {
        let short_revision = git::short_head(project).await?;
        let event = if updated_head {
            types::Event::Updated(short_revision)
        } else {
            types::Event::Resuming(short_revision)
        };
        events.send(event)?;
        execute(project, &location, updated, events).await?;
        events.send(types::Event::Finished)?;
    }
    drop(lock);
    let seconds = manifest.interval_seconds.get();
    Ok(seconds)
}
