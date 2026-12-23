//! Subcommand implementations (`plan`, `check`, `bump`, `publish`) and subprocess helpers.

use crate::cli::{BumpArgs, CheckArgs, PlanArgs, PublishArgs};
use crate::manifest::{
    NON_PUBLISHABLE_CRATES, PUBLISHABLE_CRATES, PublishableCrate, bump_root_cargo_toml,
    validate_workspace_manifests, workspace_version,
};
use crate::registry::{
    CredentialSource, query_crate_version_exists, resolve_credentials, sparse_index_url,
    wait_for_sparse_index,
};
use std::collections::BTreeMap;
use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn workspace_root() -> Result<PathBuf, String> {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    manifest_dir
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| "could not resolve workspace root from CARGO_MANIFEST_DIR".into())
}

fn user_agent(version: &str) -> String {
    format!("dldtool-rs-xtask/{version} (https://github.com/W-Mai/dldtool-rs)")
}

fn cargo_bin() -> OsString {
    env::var_os("CARGO").unwrap_or_else(|| OsString::from("cargo"))
}

struct GitState {
    branch: String,
    head_short: String,
    dirty_paths: Vec<String>,
}

fn inspect_git(root: &Path) -> Result<GitState, String> {
    let branch = run_capture(root, "git", &["rev-parse", "--abbrev-ref", "HEAD"])?;
    let head_short = run_capture(root, "git", &["rev-parse", "--short", "HEAD"])?;
    let porcelain = run_capture_raw(root, "git", &["status", "--porcelain"])?;
    let dirty_paths = porcelain
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(str::to_owned)
        .collect();
    Ok(GitState {
        branch,
        head_short,
        dirty_paths,
    })
}

fn load_workspace_manifests(root: &Path) -> Result<(String, BTreeMap<String, String>), String> {
    let root_path = root.join("Cargo.toml");
    let root_toml = fs::read_to_string(&root_path)
        .map_err(|e| format!("failed to read {}: {e}", root_path.display()))?;

    let mut members = BTreeMap::new();
    for c in PUBLISHABLE_CRATES {
        let p = root.join(c.manifest_rel_path);
        let content =
            fs::read_to_string(&p).map_err(|e| format!("failed to read {}: {e}", p.display()))?;
        members.insert(c.name.to_owned(), content);
    }
    for c in NON_PUBLISHABLE_CRATES {
        let p = root.join(c.manifest_rel_path);
        let content =
            fs::read_to_string(&p).map_err(|e| format!("failed to read {}: {e}", p.display()))?;
        members.insert(c.name.to_owned(), content);
    }
    Ok((root_toml, members))
}

pub fn run_plan(root: &Path, args: &PlanArgs) -> Result<(), String> {
    let root_toml = fs::read_to_string(root.join("Cargo.toml"))
        .map_err(|e| format!("failed to read root Cargo.toml: {e}"))?;
    let version = workspace_version(&root_toml)?;
    let git = inspect_git(root)?;
    let ua = user_agent(&version);

    println!("dldtool-rs Release Plan");
    println!("=======================");
    println!("Workspace version : {version}");
    println!("Git branch / HEAD : {} ({})", git.branch, git.head_short);
    if git.dirty_paths.is_empty() {
        println!("Working tree      : clean");
    } else {
        println!(
            "Working tree      : dirty ({} changed path(s))",
            git.dirty_paths.len()
        );
    }

    println!("\nPublishable crates (topological order):");
    for (idx, c) in PUBLISHABLE_CRATES.iter().enumerate() {
        let status = if args.offline {
            "skipped (--offline)".to_owned()
        } else {
            match query_crate_version_exists(c.name, &version, &ua)? {
                true => "PUBLISHED on crates.io".to_owned(),
                false => "unpublished on crates.io".to_owned(),
            }
        };
        let deps = if c.internal_deps.is_empty() {
            "none".to_owned()
        } else {
            c.internal_deps.join(", ")
        };
        println!(
            "  {}. {}@{} [internal deps: {}] -> {}",
            idx + 1,
            c.name,
            version,
            deps,
            status
        );
    }

    println!("\nExcluded non-publishable workspace crates (publish = false):");
    for c in NON_PUBLISHABLE_CRATES {
        println!("  - {} ({})", c.name, c.manifest_rel_path);
    }

    Ok(())
}

pub fn run_check(root: &Path, args: &CheckArgs) -> Result<(), String> {
    println!("==> [1/5] Validating workspace manifest invariants");
    let (root_toml, members) = load_workspace_manifests(root)?;
    let version = validate_workspace_manifests(&root_toml, &members).map_err(|errs| {
        format!(
            "manifest invariant validation failed:\n  - {}",
            errs.join("\n  - ")
        )
    })?;
    println!(
        "  OK: workspace version {version}, all publishable metadata & publish=false invariants passed."
    );

    println!("==> [2/5] Validating crate LICENSE files and `cargo package --list` contents");
    let root_license =
        fs::read(root.join("LICENSE")).map_err(|e| format!("failed to read root LICENSE: {e}"))?;
    for c in PUBLISHABLE_CRATES {
        let crate_license_path = root.join(c.dir_rel_path).join("LICENSE");
        let crate_license = fs::read(&crate_license_path).map_err(|e| {
            format!(
                "missing or unreadable LICENSE in {} ({}): {e}",
                c.name,
                crate_license_path.display()
            )
        })?;
        if crate_license != root_license {
            return Err(format!(
                "{} is not byte-identical to root LICENSE",
                crate_license_path.display()
            ));
        }

        let files = cargo_package_list(root, c.name, args.allow_dirty)?;
        if !files.iter().any(|f| f == "README.md") {
            return Err(format!(
                "{}: `cargo package --list` is missing README.md",
                c.name
            ));
        }
        if !files.iter().any(|f| f == "LICENSE") {
            return Err(format!(
                "{}: `cargo package --list` is missing LICENSE",
                c.name
            ));
        }
        if c.name == "dldtool-transport" {
            let leaked_mjs: Vec<&String> = files
                .iter()
                .filter(|f| f.starts_with("tests/") && f.ends_with(".mjs"))
                .collect();
            if !leaked_mjs.is_empty() {
                return Err(format!(
                    "dldtool-transport: `cargo package --list` unexpectedly includes tests/*.mjs: {leaked_mjs:?}"
                ));
            }
            if !files.iter().any(|f| f == "src/web_serial.js") {
                return Err(
                    "dldtool-transport: `cargo package --list` is missing src/web_serial.js".into(),
                );
            }
        }
        println!(
            "  OK: {} ({} packaged files; README.md & byte-identical LICENSE verified)",
            c.name,
            files.len()
        );
    }

    if args.skip_fmt {
        println!("==> [3/5] Skipping formatting check (--skip-fmt)");
    } else {
        println!("==> [3/5] Running `cargo fmt --all -- --check`");
        run_cargo_inherit(root, &["fmt", "--all", "--", "--check"], None)?;
    }

    if args.skip_clippy {
        println!("==> [4/5] Skipping Clippy (--skip-clippy)");
    } else {
        println!("==> [4/5] Running `cargo clippy --workspace --all-targets -- -D warnings`");
        run_cargo_inherit(
            root,
            &[
                "clippy",
                "--workspace",
                "--all-targets",
                "--",
                "-D",
                "warnings",
            ],
            None,
        )?;
    }

    if args.skip_tests {
        println!("==> [5/5] Skipping tests (--skip-tests)");
    } else {
        println!("==> [5/5] Running `cargo test --workspace`");
        run_cargo_inherit(root, &["test", "--workspace"], None)?;
    }

    println!("==> Running packaging dry-runs in topological order");
    let ua = user_agent(&version);
    let mut live_status: BTreeMap<&str, bool> = BTreeMap::new();
    if !args.offline {
        for c in PUBLISHABLE_CRATES {
            let exists = query_crate_version_exists(c.name, &version, &ua)?;
            live_status.insert(c.name, exists);
        }
    }

    for c in PUBLISHABLE_CRATES {
        run_package_dry_run_for_crate(
            root,
            c,
            &version,
            args.allow_dirty,
            args.offline,
            &live_status,
        )?;
    }

    println!("All release checks passed.");
    Ok(())
}

fn run_package_dry_run_for_crate(
    root: &Path,
    crate_info: &PublishableCrate,
    version: &str,
    allow_dirty: bool,
    offline: bool,
    live_status: &BTreeMap<&str, bool>,
) -> Result<(), String> {
    if crate_info.internal_deps.is_empty() {
        let mut cmd_args = vec!["publish", "--dry-run", "--locked", "-p", crate_info.name];
        if allow_dirty {
            cmd_args.push("--allow-dirty");
        }
        println!(
            "  -> {}@{version}: full `cargo {}`",
            crate_info.name,
            cmd_args.join(" ")
        );
        run_cargo_inherit(root, &cmd_args, None)?;
        return Ok(());
    }

    let missing_upstream: Vec<&str> = if offline {
        crate_info.internal_deps.to_vec()
    } else {
        crate_info
            .internal_deps
            .iter()
            .copied()
            .filter(|dep| !live_status.get(dep).copied().unwrap_or(false))
            .collect()
    };

    if missing_upstream.is_empty() {
        let mut cmd_args = vec!["publish", "--dry-run", "--locked", "-p", crate_info.name];
        if allow_dirty {
            cmd_args.push("--allow-dirty");
        }
        println!(
            "  -> {}@{version}: upstream deps are live on crates.io; running full `cargo {}`",
            crate_info.name,
            cmd_args.join(" ")
        );
        run_cargo_inherit(root, &cmd_args, None)?;
    } else {
        let mut cmd_args = vec![
            "package",
            "--no-verify",
            "--exclude-lockfile",
            "--locked",
            "-p",
            crate_info.name,
        ];
        if allow_dirty {
            cmd_args.push("--allow-dirty");
        }
        let reason = if offline {
            "offline mode skipped crates.io upstream check".to_owned()
        } else {
            let list = missing_upstream
                .iter()
                .map(|d| format!("{d}@{version}"))
                .collect::<Vec<_>>()
                .join(", ");
            format!(
                "upstream internal dep(s) [{list}] are not yet live on crates.io; full verification waits until they are published"
            )
        };
        println!(
            "  -> {}@{version}: running `cargo {}` ({reason})",
            crate_info.name,
            cmd_args.join(" ")
        );
        run_cargo_inherit(root, &cmd_args, None)?;
    }

    Ok(())
}

pub fn run_bump(root: &Path, args: &BumpArgs) -> Result<(), String> {
    let cargo_toml_path = root.join("Cargo.toml");
    let content = fs::read_to_string(&cargo_toml_path)
        .map_err(|e| format!("failed to read {}: {e}", cargo_toml_path.display()))?;
    let preview = bump_root_cargo_toml(&content, &args.version)?;

    println!(
        "Version bump: {} -> {}{}",
        preview.old_version,
        preview.new_version,
        if args.dry_run { " (DRY-RUN)" } else { "" }
    );

    if preview.changes.is_empty() {
        println!("No changes needed (already at {}).", preview.new_version);
        return Ok(());
    }

    for change in &preview.changes {
        println!("  Cargo.toml:{}", change.line_number);
        println!("    - {}", change.before);
        println!("    + {}", change.after);
    }

    if args.dry_run {
        println!("Dry-run complete: no files were modified.");
        return Ok(());
    }

    fs::write(&cargo_toml_path, &preview.updated_content)
        .map_err(|e| format!("failed to write {}: {e}", cargo_toml_path.display()))?;
    println!(
        "Updated {}. Refreshing Cargo.lock...",
        cargo_toml_path.display()
    );

    // `cargo metadata --format-version 1` refreshes workspace package versions in Cargo.lock
    // without upgrading unrelated external dependencies.
    let output = Command::new(cargo_bin())
        .current_dir(root)
        .args(["metadata", "--format-version", "1"])
        .output()
        .map_err(|e| format!("failed to run `cargo metadata`: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "`cargo metadata` failed while refreshing Cargo.lock: {stderr}"
        ));
    }

    println!(
        "Bumped workspace version to {} and refreshed Cargo.lock.",
        preview.new_version
    );
    Ok(())
}

pub fn run_publish(root: &Path, args: &PublishArgs) -> Result<(), String> {
    let root_toml = fs::read_to_string(root.join("Cargo.toml"))
        .map_err(|e| format!("failed to read root Cargo.toml: {e}"))?;
    let version = workspace_version(&root_toml)?;
    let ua = user_agent(&version);

    if !args.execute {
        println!("dldtool-rs Publish Dry-Run (pass --execute to actually publish)");
        println!("===============================================================");
        if args.skip_checks {
            println!("Skipping preflight checks (--skip-checks).");
        } else {
            run_check(
                root,
                &CheckArgs {
                    allow_dirty: args.allow_dirty,
                    skip_fmt: false,
                    skip_clippy: false,
                    skip_tests: false,
                    offline: false,
                },
            )?;
        }

        println!("\nOrdered execution plan for version {version}:");
        for (idx, c) in PUBLISHABLE_CRATES.iter().enumerate() {
            let exists = query_crate_version_exists(c.name, &version, &ua)?;
            let dirty_flag = if args.allow_dirty {
                " --allow-dirty"
            } else {
                ""
            };
            if exists {
                println!(
                    "  Step {}: {}@{version} -> ALREADY PUBLISHED on crates.io (would skip)",
                    idx + 1,
                    c.name
                );
            } else {
                println!(
                    "  Step {}: {}@{version} -> would run `cargo publish -p {} --locked{dirty_flag}`",
                    idx + 1,
                    c.name,
                    c.name
                );
            }
            if idx + 1 < PUBLISHABLE_CRATES.len() {
                let idx_url = sparse_index_url(c.name)?;
                println!(
                    "          then wait for {idx_url} to advertise {version} (poll every {}s, timeout {}s)",
                    args.poll_interval, args.timeout
                );
            }
        }
        println!("\nDry-run complete. No crates were published.");
        return Ok(());
    }

    // --execute mode: fail fast on dirty tree and missing credentials before running checks.
    let git = inspect_git(root)?;
    if !args.allow_dirty && !git.dirty_paths.is_empty() {
        return Err(format!(
            "git working tree has {} uncommitted change(s); commit/stash first or pass --allow-dirty",
            git.dirty_paths.len()
        ));
    }

    let creds = resolve_credentials(args.token_env.as_deref())?;
    println!("Using crates.io credentials from {}", creds.describe());

    if !args.skip_checks {
        run_check(
            root,
            &CheckArgs {
                allow_dirty: args.allow_dirty,
                skip_fmt: false,
                skip_clippy: false,
                skip_tests: false,
                offline: false,
            },
        )?;
    }

    let token_override = match &creds {
        CredentialSource::EnvOverride { value, .. } => Some(value.as_str()),
        CredentialSource::DefaultEnv | CredentialSource::CredentialsFile(_) => None,
    };

    for (idx, c) in PUBLISHABLE_CRATES.iter().enumerate() {
        if query_crate_version_exists(c.name, &version, &ua)? {
            println!(
                "==> {}@{version} is already published on crates.io; skipping.",
                c.name
            );
        } else {
            let mut cmd_args = vec!["publish", "-p", c.name, "--locked"];
            if args.allow_dirty {
                cmd_args.push("--allow-dirty");
            }
            println!(
                "==> Publishing {}@{version} (`cargo {}`)",
                c.name,
                cmd_args.join(" ")
            );
            run_cargo_inherit(root, &cmd_args, token_override)?;
        }

        if idx + 1 < PUBLISHABLE_CRATES.len() {
            println!(
                "==> Waiting for {}@{version} to appear in crates.io sparse index...",
                c.name
            );
            wait_for_sparse_index(c.name, &version, &ua, args.poll_interval, args.timeout)?;
        }
    }

    println!("All publishable crates for version {version} are published.");
    Ok(())
}

fn cargo_package_list(
    root: &Path,
    crate_name: &str,
    allow_dirty: bool,
) -> Result<Vec<String>, String> {
    let mut args = vec!["package", "--list", "-p", crate_name];
    if allow_dirty {
        args.push("--allow-dirty");
    }
    let output = Command::new(cargo_bin())
        .current_dir(root)
        .args(&args)
        .output()
        .map_err(|e| format!("failed to run `cargo {}`: {e}", args.join(" ")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "`cargo {}` failed:\n{}",
            args.join(" "),
            stderr.trim()
        ));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    Ok(stdout
        .lines()
        .map(|line| line.trim().replace('\\', "/"))
        .filter(|line| !line.is_empty())
        .collect())
}

fn run_cargo_inherit(
    root: &Path,
    args: &[&str],
    token_override: Option<&str>,
) -> Result<(), String> {
    let mut cmd = Command::new(cargo_bin());
    cmd.current_dir(root).args(args);
    if let Some(token) = token_override {
        cmd.env("CARGO_REGISTRY_TOKEN", token);
    }
    let status = cmd
        .status()
        .map_err(|e| format!("failed to spawn `cargo {}`: {e}", args.join(" ")))?;
    if !status.success() {
        return Err(format!(
            "`cargo {}` exited with status {status}",
            args.join(" ")
        ));
    }
    Ok(())
}

fn run_capture(root: &Path, program: &str, args: &[&str]) -> Result<String, String> {
    run_capture_raw(root, program, args).map(|s| s.trim().to_owned())
}

fn run_capture_raw(root: &Path, program: &str, args: &[&str]) -> Result<String, String> {
    let output = Command::new(program)
        .current_dir(root)
        .args(args)
        .output()
        .map_err(|e| format!("failed to execute `{program} {}`: {e}", args.join(" ")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "`{program} {}` failed: {}",
            args.join(" "),
            stderr.trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}
