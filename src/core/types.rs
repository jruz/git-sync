#[derive(Debug)]
pub enum Event {
    ActionFinished {
        command: String,
        output: std::process::Output,
    },
    Dirty,
    Finished,
    Interval(u64),
    Resuming(String),
    UpToDate,
    Updated(String),
}
