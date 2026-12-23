//! Command-line argument parsing for `cargo xtask`.

use crate::semver::validate_semver;

pub const DEFAULT_POLL_INTERVAL_SECS: u64 = 10;
pub const DEFAULT_TIMEOUT_SECS: u64 = 300;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Help(Option<HelpTopic>),
    Plan(PlanArgs),
    Check(CheckArgs),
    Bump(BumpArgs),
    Publish(PublishArgs),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelpTopic {
    Plan,
    Check,
    Bump,
    Publish,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PlanArgs {
    pub offline: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CheckArgs {
    pub allow_dirty: bool,
    pub skip_fmt: bool,
    pub skip_clippy: bool,
    pub skip_tests: bool,
    pub offline: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BumpArgs {
    pub version: String,
    pub dry_run: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublishArgs {
    pub execute: bool,
    pub allow_dirty: bool,
    pub skip_checks: bool,
    pub poll_interval: u64,
    pub timeout: u64,
    pub token_env: Option<String>,
}

impl Default for PublishArgs {
    fn default() -> Self {
        Self {
            execute: false,
            allow_dirty: false,
            skip_checks: false,
            poll_interval: DEFAULT_POLL_INTERVAL_SECS,
            timeout: DEFAULT_TIMEOUT_SECS,
            token_env: None,
        }
    }
}

pub fn parse_args<I, S>(args: I) -> Result<Command, String>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let raw: Vec<String> = args.into_iter().map(Into::into).collect();
    let Some((first, rest)) = raw.split_first() else {
        return Ok(Command::Help(None));
    };

    match first.as_str() {
        "-h" | "--help" | "help" => {
            let topic = match rest.first().map(String::as_str) {
                None => None,
                Some("plan") => Some(HelpTopic::Plan),
                Some("check") => Some(HelpTopic::Check),
                Some("bump") => Some(HelpTopic::Bump),
                Some("publish") => Some(HelpTopic::Publish),
                Some(other) => return Err(format!("unknown help topic '{other}'")),
            };
            Ok(Command::Help(topic))
        }
        "plan" => parse_plan(rest),
        "check" => parse_check(rest),
        "bump" => parse_bump(rest),
        "publish" => parse_publish(rest),
        other => Err(format!(
            "unknown subcommand '{other}'. Run `cargo xtask --help` for usage."
        )),
    }
}

fn parse_plan(args: &[String]) -> Result<Command, String> {
    let mut parsed = PlanArgs::default();
    for arg in args {
        match arg.as_str() {
            "-h" | "--help" => return Ok(Command::Help(Some(HelpTopic::Plan))),
            "--offline" => parsed.offline = true,
            other => return Err(format!("unknown option '{other}' for `plan`")),
        }
    }
    Ok(Command::Plan(parsed))
}

fn parse_check(args: &[String]) -> Result<Command, String> {
    let mut parsed = CheckArgs::default();
    for arg in args {
        match arg.as_str() {
            "-h" | "--help" => return Ok(Command::Help(Some(HelpTopic::Check))),
            "--allow-dirty" => parsed.allow_dirty = true,
            "--skip-fmt" => parsed.skip_fmt = true,
            "--skip-clippy" => parsed.skip_clippy = true,
            "--skip-tests" => parsed.skip_tests = true,
            "--offline" => parsed.offline = true,
            other => return Err(format!("unknown option '{other}' for `check`")),
        }
    }
    Ok(Command::Check(parsed))
}

fn parse_bump(args: &[String]) -> Result<Command, String> {
    let mut version: Option<String> = None;
    let mut dry_run = false;

    for arg in args {
        match arg.as_str() {
            "-h" | "--help" => return Ok(Command::Help(Some(HelpTopic::Bump))),
            "--dry-run" => dry_run = true,
            other if other.starts_with('-') => {
                return Err(format!("unknown option '{other}' for `bump`"));
            }
            positional => {
                if version.is_some() {
                    return Err(format!(
                        "unexpected extra argument '{positional}' for `bump`"
                    ));
                }
                version = Some(positional.to_owned());
            }
        }
    }

    let version = version.ok_or_else(|| {
        "missing <semver> argument for `bump`. Example: `cargo xtask bump 1.0.1 --dry-run`"
            .to_owned()
    })?;
    validate_semver(&version)?;
    Ok(Command::Bump(BumpArgs { version, dry_run }))
}

fn parse_publish(args: &[String]) -> Result<Command, String> {
    let mut parsed = PublishArgs::default();
    let mut idx = 0;

    while idx < args.len() {
        let arg = args[idx].as_str();
        match arg {
            "-h" | "--help" => return Ok(Command::Help(Some(HelpTopic::Publish))),
            "--execute" => parsed.execute = true,
            "--allow-dirty" => parsed.allow_dirty = true,
            "--skip-checks" => parsed.skip_checks = true,
            "--poll-interval" => {
                idx += 1;
                let value = args
                    .get(idx)
                    .ok_or_else(|| "--poll-interval requires a value in seconds".to_owned())?;
                parsed.poll_interval = parse_positive_u64("--poll-interval", value)?;
            }
            "--timeout" => {
                idx += 1;
                let value = args
                    .get(idx)
                    .ok_or_else(|| "--timeout requires a value in seconds".to_owned())?;
                parsed.timeout = parse_positive_u64("--timeout", value)?;
            }
            "--token-env" => {
                idx += 1;
                let value = args.get(idx).ok_or_else(|| {
                    "--token-env requires an environment variable name".to_owned()
                })?;
                if value.trim().is_empty() || value.starts_with('-') {
                    return Err(format!("invalid environment variable name '{value}'"));
                }
                parsed.token_env = Some(value.clone());
            }
            other => {
                if let Some(val) = other.strip_prefix("--poll-interval=") {
                    parsed.poll_interval = parse_positive_u64("--poll-interval", val)?;
                } else if let Some(val) = other.strip_prefix("--timeout=") {
                    parsed.timeout = parse_positive_u64("--timeout", val)?;
                } else if let Some(val) = other.strip_prefix("--token-env=") {
                    if val.trim().is_empty() {
                        return Err("--token-env requires a non-empty variable name".into());
                    }
                    parsed.token_env = Some(val.to_owned());
                } else {
                    return Err(format!("unknown option '{other}' for `publish`"));
                }
            }
        }
        idx += 1;
    }

    Ok(Command::Publish(parsed))
}

fn parse_positive_u64(flag: &str, raw: &str) -> Result<u64, String> {
    let secs: u64 = raw
        .parse()
        .map_err(|_| format!("{flag} expects a positive integer, got '{raw}'"))?;
    if secs == 0 {
        return Err(format!("{flag} must be at least 1 second"));
    }
    Ok(secs)
}

pub fn help_text(topic: Option<HelpTopic>) -> &'static str {
    match topic {
        None => {
            "\
dldtool-rs workspace release automation

USAGE:
    cargo xtask <SUBCOMMAND> [OPTIONS]

SUBCOMMANDS:
    plan       Show workspace version, topological publish order, git state, and crates.io status
    check      Validate manifest invariants, formatting, Clippy, tests, and packaging dry-runs
    bump       Update workspace version and internal dependency versions to a new SemVer
    publish    Dry-run (default) or execute ordered crates.io publishing with index waits
    help       Show help for a subcommand

Run `cargo xtask <SUBCOMMAND> --help` for subcommand details."
        }
        Some(HelpTopic::Plan) => {
            "\
Show workspace release plan and crates.io status

USAGE:
    cargo xtask plan [--offline]

OPTIONS:
    --offline    Skip live crates.io API status queries
    -h, --help   Print help"
        }
        Some(HelpTopic::Check) => {
            "\
Validate workspace manifests, quality gates, and packaging dry-runs

USAGE:
    cargo xtask check [OPTIONS]

OPTIONS:
    --allow-dirty    Allow uncommitted git changes during cargo package/publish dry-runs
    --skip-fmt       Skip `cargo fmt --all -- --check`
    --skip-clippy    Skip `cargo clippy --workspace --all-targets -- -D warnings`
    --skip-tests     Skip `cargo test --workspace`
    --offline        Skip live crates.io API queries when selecting package verification mode
    -h, --help       Print help"
        }
        Some(HelpTopic::Bump) => {
            "\
Bump workspace version and internal [workspace.dependencies] versions

USAGE:
    cargo xtask bump <SEMVER> [--dry-run]

OPTIONS:
    --dry-run    Print planned changes without modifying Cargo.toml or Cargo.lock
    -h, --help   Print help"
        }
        Some(HelpTopic::Publish) => {
            "\
Publish crates in topological order (dry-run by default)

USAGE:
    cargo xtask publish [OPTIONS]

OPTIONS:
    --execute                 Actually publish crates to crates.io (default is safe dry-run)
    --allow-dirty             Allow uncommitted git changes
    --skip-checks             Skip running `cargo xtask check` before publishing
    --poll-interval <SECS>    Seconds between sparse-index polls (default: 10)
    --timeout <SECS>          Maximum seconds to wait for index propagation (default: 300)
    --token-env <VAR>         Read crates.io token from environment variable VAR
    -h, --help                Print help"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_help() {
        assert_eq!(parse_args(Vec::<&str>::new()), Ok(Command::Help(None)));
        assert_eq!(parse_args(["--help"]), Ok(Command::Help(None)));
        assert_eq!(
            parse_args(["publish", "--help"]),
            Ok(Command::Help(Some(HelpTopic::Publish)))
        );
        assert_eq!(parse_args(["plan"]), Ok(Command::Plan(PlanArgs::default())));
        assert_eq!(
            parse_args(["check"]),
            Ok(Command::Check(CheckArgs::default()))
        );
        assert_eq!(
            parse_args(["publish"]),
            Ok(Command::Publish(PublishArgs::default()))
        );
    }

    #[test]
    fn parses_all_flags() {
        assert_eq!(
            parse_args(["plan", "--offline"]),
            Ok(Command::Plan(PlanArgs { offline: true }))
        );
        assert_eq!(
            parse_args([
                "check",
                "--allow-dirty",
                "--skip-fmt",
                "--skip-clippy",
                "--skip-tests",
                "--offline",
            ]),
            Ok(Command::Check(CheckArgs {
                allow_dirty: true,
                skip_fmt: true,
                skip_clippy: true,
                skip_tests: true,
                offline: true,
            }))
        );
        assert_eq!(
            parse_args(["bump", "1.2.3-rc.1", "--dry-run"]),
            Ok(Command::Bump(BumpArgs {
                version: "1.2.3-rc.1".into(),
                dry_run: true,
            }))
        );
        assert_eq!(
            parse_args([
                "publish",
                "--execute",
                "--allow-dirty",
                "--skip-checks",
                "--poll-interval",
                "15",
                "--timeout=600",
                "--token-env",
                "CRATES_IO_TOKEN",
            ]),
            Ok(Command::Publish(PublishArgs {
                execute: true,
                allow_dirty: true,
                skip_checks: true,
                poll_interval: 15,
                timeout: 600,
                token_env: Some("CRATES_IO_TOKEN".into()),
            }))
        );
    }

    #[test]
    fn rejects_invalid_args() {
        assert!(parse_args(["unknown"]).is_err());
        assert!(parse_args(["plan", "--bogus"]).is_err());
        assert!(parse_args(["bump"]).is_err());
        assert!(parse_args(["bump", "v1.0.1"]).is_err());
        assert!(parse_args(["bump", "1.0.1", "extra"]).is_err());
        assert!(parse_args(["publish", "--poll-interval", "0"]).is_err());
        assert!(parse_args(["publish", "--timeout", "abc"]).is_err());
        assert!(parse_args(["publish", "--token-env"]).is_err());
        assert!(parse_args(["publish", "--token-env="]).is_err());
    }
}
