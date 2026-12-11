#[derive(Debug)]
pub enum Event {
    ActionFinished {
        command: String,
        output: std::process::Output,
    },
    Dirty,
    Finished,
    Resuming(String),
    Updated(String),
}
