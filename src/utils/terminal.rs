use std::{io, thread};

use rustix::{event, process, termios};
use tokio::sync::oneshot;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("terminal input closed")]
    Closed,
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error(transparent)]
    Listener(#[from] oneshot::error::RecvError),
    #[error("key listener stopped")]
    Stopped,
    #[error(transparent)]
    System(#[from] rustix::io::Errno),
}

pub fn is_foreground() -> bool {
    let input = io::stdin();
    let group = process::getpgrp();
    termios::tcgetpgrp(&input) == Ok(group)
}

pub fn capture() -> Result<Option<termios::Termios>, Error> {
    if !is_foreground() {
        return Ok(None);
    }
    let input = io::stdin();
    let mode = termios::tcgetattr(&input)?;
    let captured = Some(mode);
    Ok(captured)
}

pub fn restore(mode: &termios::Termios) -> Result<(), Error> {
    if is_foreground() {
        let input = io::stdin();
        termios::tcsetattr(&input, termios::OptionalActions::Now, mode)?;
    }
    Ok(())
}

pub fn listen(original: &termios::Termios) -> Result<(), Error> {
    let mut mode = original.clone();
    let line_editing = termios::LocalModes::ICANON | termios::LocalModes::ECHO;
    mode.local_modes.remove(line_editing);
    mode.special_codes[termios::SpecialCodeIndex::VMIN] = 0;
    mode.special_codes[termios::SpecialCodeIndex::VTIME] = 0;
    restore(&mode)
}

fn read_input(input: &io::Stdin, stop: &io::PipeReader) -> Result<Vec<u8>, Error> {
    let keyboard = event::PollFd::new(input, event::PollFlags::IN);
    let cancellation = event::PollFd::new(stop, event::PollFlags::IN);
    let mut sources = [keyboard, cancellation];
    rustix::io::retry_on_intr(|| event::poll(&mut sources, None))?;
    let [_, stopped] = sources;
    if !stopped.revents().is_empty() {
        return Err(Error::Stopped);
    }
    let mut buffer: [u8; 64] = [0; 64];
    let count = rustix::io::read(input, &mut buffer)?;
    if count == 0 {
        return Err(Error::Closed);
    }
    let bytes = buffer.into_iter().take(count).collect();
    Ok(bytes)
}

fn read_key(key: u8, stop: &io::PipeReader) -> Result<(), Error> {
    let input = io::stdin();
    while !read_input(&input, stop)?.contains(&key) {}
    Ok(())
}

#[tracing::instrument]
pub async fn pressed(key: u8) -> Result<(), Error> {
    let (stop, _listening) = io::pipe()?;
    let (sender, receiver) = oneshot::channel();
    thread::spawn(move || {
        let result = read_key(key, &stop);
        sender.send(result)
    });
    receiver.await??;
    Ok(())
}
