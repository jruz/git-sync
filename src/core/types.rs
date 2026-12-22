#[derive(Debug)]
pub enum Event {
    ActionFinished {
        command: String,
        output: std::process::Output,
    },
    ActionStarted(String),
    Checking,
    Finished,
    Interval(u64),
    Requested,
    Resuming(String),
    UpToDate,
    Updated(String),
}
