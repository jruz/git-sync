#[derive(Debug)]
pub enum Event {
    ActionFinished {
        command: String,
        output: std::process::Output,
    },
    Finished,
    Interval(u64),
    Resuming(String),
    UpToDate,
    Updated(String),
}
