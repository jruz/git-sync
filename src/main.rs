mod commands;
mod core;
mod libs;
mod utils;

use std::process::ExitCode;

use clap::Parser as _;
use commands::version;
use utils::output::Output;

#[derive(Debug, clap::Parser)]
#[command(version = version::text(), about = "Synchronize Git projects and run matching actions")]
struct Arguments {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, clap::Subcommand)]
enum Command {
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
