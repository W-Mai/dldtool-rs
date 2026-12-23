//! Workspace release automation entrypoint (`cargo xtask`).

mod cli;
mod manifest;
mod ops;
mod registry;
mod semver;

use std::env;
use std::process::ExitCode;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let cmd = cli::parse_args(env::args().skip(1))?;
    if let cli::Command::Help(topic) = cmd {
        println!("{}", cli::help_text(topic));
        return Ok(());
    }

    let root = ops::workspace_root()?;
    match cmd {
        cli::Command::Help(_) => unreachable!(),
        cli::Command::Plan(args) => ops::run_plan(&root, &args),
        cli::Command::Check(args) => ops::run_check(&root, &args),
        cli::Command::Bump(args) => ops::run_bump(&root, &args),
        cli::Command::Publish(args) => ops::run_publish(&root, &args),
    }
}
