mod commands;
mod core;
mod libs;
mod utils;

use std::process::ExitCode;

use clap::Parser as _;
use commands::version;
use utils::output::Output;

const HELP: &str = r#"Run git-sync without arguments to pull once and run matching actions.
Run it from the folder containing git-sync.toml.

Configuration example (git-sync.toml):
  interval_seconds = 600

  [[actions]]
  paths = ["Cargo.toml", "Cargo.lock", "src/**"]
  command = "cargo install --path ."

Configuration rules:
  interval_seconds and actions are required; actions may be an empty array.
  Each action requires paths and command. command is a nonblank shell string.
  interval_seconds is a positive integer in seconds; 600 is 10 minutes.
  Scheduling is not implemented yet.
  paths is a nonempty list of folder-relative glob patterns.
  * matches within one directory; ** matches recursively.
  Any matching changed path triggers its action once.
  Actions run in declaration order. A failed command stops synchronization.
  Commands run with sh -c in this folder and inherit your environment.
  Shell aliases and functions are not inherited. Use trusted manifests only.
  Diagnostic action and pattern indexes start at zero.

Examples:
  git-sync init       Create a Rust example with a 10-minute interval.
  git-sync init --js  Create a JavaScript/pnpm example with a 10-minute interval.
  git-sync check      Validate configuration without pulling or running commands.
  git-sync            Synchronize once. Clean, unchanged worktrees are silent.
                      Always pull with rebase and autostash. Warn if dirty."#;

#[derive(Debug, clap::Parser)]
#[command(version = version::text(), about = "Synchronize Git projects and run matching actions", after_help = HELP)]
struct Arguments {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, clap::Subcommand)]
enum Command {
    #[command(about = "Validate git-sync.toml without pulling or running commands")]
    Check,
    #[command(about = "Create an example git-sync.toml manifest")]
    Init {
        #[arg(long, help = "Create an example for a JavaScript/pnpm project")]
        js: bool,
    },
    #[command(about = "Show version and build metadata")]
    Version,
}

async fn run(command: Option<Command>) -> Output {
    match command {
        Some(Command::Check) => commands::check::run().await,
        Some(Command::Init { js }) => commands::init::run(js).await,
        Some(Command::Version) => version::run(),
        None => commands::sync::run().await,
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let arguments = Arguments::parse();
    let output = run(arguments.command).await;
    if output.success {
        print!("{}", output.text);
        return ExitCode::SUCCESS;
    }
    eprint!("{}", output.text);
    ExitCode::FAILURE
}
