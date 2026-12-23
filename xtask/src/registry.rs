//! crates.io API, sparse-index path derivation, polling, and credential discovery.

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

const CRATES_IO_API_BASE: &str = "https://crates.io/api/v1/crates";
const SPARSE_INDEX_BASE: &str = "https://index.crates.io";

/// Derives the Cargo sparse-index relative path for a crate name per RFC 2789:
/// - 1 char:  `1/<name>`
/// - 2 chars: `2/<name>`
/// - 3 chars: `3/<first>/<name>`
/// - 4+ chars: `<first2>/<next2>/<name>`
pub fn sparse_index_path(crate_name: &str) -> Result<String, String> {
    if crate_name.is_empty()
        || !crate_name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(format!("invalid crate name '{crate_name}'"));
    }
    let lower = crate_name.to_ascii_lowercase();
    let path = match lower.len() {
        1 => format!("1/{lower}"),
        2 => format!("2/{lower}"),
        3 => format!("3/{}/{lower}", &lower[..1]),
        _ => format!("{}/{}/{lower}", &lower[..2], &lower[2..4]),
    };
    Ok(path)
}

pub fn sparse_index_url(crate_name: &str) -> Result<String, String> {
    Ok(format!(
        "{SPARSE_INDEX_BASE}/{}",
        sparse_index_path(crate_name)?
    ))
}

pub fn crates_io_version_url(crate_name: &str, version: &str) -> String {
    format!("{CRATES_IO_API_BASE}/{crate_name}/{version}")
}

/// Checks whether a newline-delimited JSON sparse-index payload contains an unyanked
/// entry for `version`.
pub fn sparse_index_contains_version(body: &str, version: &str) -> bool {
    let needle_compact = format!("\"vers\":\"{version}\"");
    let needle_spaced = format!("\"vers\": \"{version}\"");
    body.lines().any(|line| {
        let trimmed = line.trim();
        (trimmed.contains(&needle_compact) || trimmed.contains(&needle_spaced))
            && !trimmed.contains("\"yanked\":true")
            && !trimmed.contains("\"yanked\": true")
    })
}

/// Queries crates.io API to check if `<crate_name>@<version>` is already published.
pub fn query_crate_version_exists(
    crate_name: &str,
    version: &str,
    user_agent: &str,
) -> Result<bool, String> {
    let url = crates_io_version_url(crate_name, version);
    let (status, _body) = http_get(&url, user_agent)?;
    match status {
        200 => Ok(true),
        404 => Ok(false),
        other => Err(format!(
            "unexpected HTTP {other} from crates.io API for {crate_name}@{version}"
        )),
    }
}

/// Polls the crates.io sparse index until `<crate_name>@<version>` is visible or times out.
pub fn wait_for_sparse_index(
    crate_name: &str,
    version: &str,
    user_agent: &str,
    poll_interval_secs: u64,
    timeout_secs: u64,
) -> Result<(), String> {
    let url = sparse_index_url(crate_name)?;
    let start = Instant::now();
    let timeout = Duration::from_secs(timeout_secs);
    let interval = Duration::from_secs(poll_interval_secs);

    loop {
        match http_get(&url, user_agent) {
            Ok((200, body)) if sparse_index_contains_version(&body, version) => {
                println!(
                    "  [index] {crate_name}@{version} is now live in sparse index ({:.1}s)",
                    start.elapsed().as_secs_f64()
                );
                return Ok(());
            }
            Ok((status, _)) => {
                let elapsed = start.elapsed();
                if elapsed >= timeout {
                    return Err(format!(
                        "timed out after {timeout_secs}s waiting for {crate_name}@{version} in sparse index ({url}, last HTTP {status})"
                    ));
                }
                println!(
                    "  [index] waiting for {crate_name}@{version} (HTTP {status}, {:.0}s/{timeout_secs}s)...",
                    elapsed.as_secs_f64()
                );
            }
            Err(err) => {
                let elapsed = start.elapsed();
                if elapsed >= timeout {
                    return Err(format!(
                        "timed out after {timeout_secs}s waiting for {crate_name}@{version} in sparse index: {err}"
                    ));
                }
                println!(
                    "  [index] transient error querying {url} ({err}); retrying in {poll_interval_secs}s..."
                );
            }
        }
        thread::sleep(interval);
    }
}

fn http_get(url: &str, user_agent: &str) -> Result<(u16, String), String> {
    let output = Command::new("curl")
        .args([
            "-sS",
            "-L",
            "--connect-timeout",
            "10",
            "--max-time",
            "20",
            "-A",
            user_agent,
            "-w",
            "\n%{http_code}",
            url,
        ])
        .output()
        .map_err(|e| format!("failed to execute `curl`: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("curl request to {url} failed: {}", stderr.trim()));
    }

    let text = String::from_utf8_lossy(&output.stdout);
    let (body, code_str) = text
        .rsplit_once('\n')
        .ok_or_else(|| format!("malformed curl output for {url}"))?;
    let status: u16 = code_str.trim().parse().map_err(|_| {
        format!(
            "invalid HTTP status '{}' from curl for {url}",
            code_str.trim()
        )
    })?;
    Ok((status, body.to_owned()))
}

pub enum CredentialSource {
    /// Pass this token via `CARGO_REGISTRY_TOKEN` to `cargo publish`.
    EnvOverride { var_name: String, value: String },
    /// `CARGO_REGISTRY_TOKEN` is already present in the environment.
    DefaultEnv,
    /// Found a Cargo credentials file on disk.
    CredentialsFile(PathBuf),
}

impl CredentialSource {
    pub fn describe(&self) -> String {
        match self {
            Self::EnvOverride { var_name, .. } => format!("env:{var_name}"),
            Self::DefaultEnv => "env:CARGO_REGISTRY_TOKEN".into(),
            Self::CredentialsFile(path) => format!("file:{}", path.display()),
        }
    }
}

/// Resolves crates.io publishing credentials without ever exposing secret values in logs.
pub fn resolve_credentials(token_env: Option<&str>) -> Result<CredentialSource, String> {
    resolve_credentials_with(
        token_env,
        |key| env::var(key).ok(),
        default_cargo_home(),
        |path| path.is_file(),
    )
}

fn default_cargo_home() -> Option<PathBuf> {
    if let Some(cargo_home) = env::var_os("CARGO_HOME")
        && !cargo_home.is_empty()
    {
        return Some(PathBuf::from(cargo_home));
    }
    if let Some(home) = env::var_os("HOME").or_else(|| env::var_os("USERPROFILE"))
        && !home.is_empty()
    {
        return Some(PathBuf::from(home).join(".cargo"));
    }
    None
}

fn resolve_credentials_with<FEnv, FFile>(
    token_env: Option<&str>,
    get_env: FEnv,
    cargo_home: Option<PathBuf>,
    file_exists: FFile,
) -> Result<CredentialSource, String>
where
    FEnv: Fn(&str) -> Option<String>,
    FFile: Fn(&Path) -> bool,
{
    if let Some(var_name) = token_env {
        let value = get_env(var_name)
            .filter(|v| !v.trim().is_empty())
            .ok_or_else(|| {
                format!(
                    "crates.io token environment variable '{var_name}' (from --token-env) is unset or empty"
                )
            })?;
        return Ok(CredentialSource::EnvOverride {
            var_name: var_name.to_owned(),
            value,
        });
    }

    if get_env("CARGO_REGISTRY_TOKEN")
        .filter(|v| !v.trim().is_empty())
        .is_some()
    {
        return Ok(CredentialSource::DefaultEnv);
    }

    if let Some(home) = cargo_home {
        for filename in ["credentials.toml", "credentials"] {
            let candidate = home.join(filename);
            if file_exists(&candidate) {
                return Ok(CredentialSource::CredentialsFile(candidate));
            }
        }
    }

    Err(
        "no crates.io credentials found: set CARGO_REGISTRY_TOKEN, pass --token-env <VAR>, or run `cargo login` to create ~/.cargo/credentials.toml"
            .into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derives_sparse_index_paths_per_cargo_spec() {
        assert_eq!(sparse_index_path("a").unwrap(), "1/a");
        assert_eq!(sparse_index_path("ab").unwrap(), "2/ab");
        assert_eq!(sparse_index_path("abc").unwrap(), "3/a/abc");
        assert_eq!(
            sparse_index_path("dldtool-core").unwrap(),
            "dl/dt/dldtool-core"
        );
        assert_eq!(
            sparse_index_path("DldTool-CLI").unwrap(),
            "dl/dt/dldtool-cli"
        );
        assert!(sparse_index_path("").is_err());
        assert!(sparse_index_path("bad/name").is_err());
    }

    #[test]
    fn matches_unyanked_version_in_sparse_index_payload() {
        let payload = concat!(
            r#"{"name":"dldtool-core","vers":"0.9.0","deps":[],"yanked":true}"#,
            "\n",
            r#"{"name":"dldtool-core","vers":"1.0.0","deps":[],"yanked":false}"#,
            "\n",
        );
        assert!(sparse_index_contains_version(payload, "1.0.0"));
        assert!(!sparse_index_contains_version(payload, "0.9.0"));
        assert!(!sparse_index_contains_version(payload, "1.0.1"));
    }

    #[test]
    fn resolves_credentials_precedence_and_errors() {
        let err =
            resolve_credentials_with(None, |_| None, Some(PathBuf::from("/tmp/none")), |_| false);
        assert!(err.is_err());

        let env_custom = resolve_credentials_with(
            Some("MY_TOKEN"),
            |k| (k == "MY_TOKEN").then(|| "secret".into()),
            None,
            |_| false,
        )
        .unwrap();
        assert_eq!(env_custom.describe(), "env:MY_TOKEN");

        let env_missing = resolve_credentials_with(
            Some("MY_TOKEN"),
            |k| (k == "CARGO_REGISTRY_TOKEN").then(|| "other".into()),
            None,
            |_| true,
        );
        assert!(env_missing.is_err());

        let file_cred = resolve_credentials_with(
            None,
            |_| None,
            Some(PathBuf::from("/home/user/.cargo")),
            |p| p.ends_with("credentials.toml"),
        )
        .unwrap();
        assert!(file_cred.describe().contains("credentials.toml"));
    }
}
