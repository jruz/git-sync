#[derive(Debug)]
pub enum Event {
    ActionFinished {
        command: String,
        output: std::process::Output,
    },
    Finished,
    Resuming(String),
    Updated(String),
}
