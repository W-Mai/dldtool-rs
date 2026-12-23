//! Workspace crate inventory, Cargo.toml invariant validation, and version bumping.

use crate::semver::validate_semver;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PublishableCrate {
    pub name: &'static str,
    pub manifest_rel_path: &'static str,
    pub dir_rel_path: &'static str,
    pub internal_deps: &'static [&'static str],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NonPublishableCrate {
    pub name: &'static str,
    pub manifest_rel_path: &'static str,
}

/// Publishable crates in strict topological publish order.
pub const PUBLISHABLE_CRATES: &[PublishableCrate] = &[
    PublishableCrate {
        name: "dldtool-core",
        manifest_rel_path: "crates/dldtool-core/Cargo.toml",
        dir_rel_path: "crates/dldtool-core",
        internal_deps: &[],
    },
    PublishableCrate {
        name: "dldtool-transport",
        manifest_rel_path: "crates/dldtool-transport/Cargo.toml",
        dir_rel_path: "crates/dldtool-transport",
        internal_deps: &["dldtool-core"],
    },
    PublishableCrate {
        name: "dldtool-cli",
        manifest_rel_path: "crates/dldtool-cli/Cargo.toml",
        dir_rel_path: "crates/dldtool-cli",
        internal_deps: &["dldtool-core", "dldtool-transport"],
    },
];

/// Workspace members explicitly excluded from crates.io publishing.
pub const NON_PUBLISHABLE_CRATES: &[NonPublishableCrate] = &[
    NonPublishableCrate {
        name: "dldtool-wasm",
        manifest_rel_path: "crates/dldtool-wasm/Cargo.toml",
    },
    NonPublishableCrate {
        name: "xtask",
        manifest_rel_path: "xtask/Cargo.toml",
    },
];

/// Internal crates pinned under `[workspace.dependencies]` in root `Cargo.toml`.
pub const INTERNAL_WORKSPACE_DEPS: &[&str] = &["dldtool-core", "dldtool-transport"];

const REQUIRED_METADATA_FIELDS: &[&str] = &[
    "description",
    "license",
    "repository",
    "readme",
    "keywords",
    "categories",
    "rust-version",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineChange {
    pub line_number: usize,
    pub before: String,
    pub after: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BumpPreview {
    pub old_version: String,
    pub new_version: String,
    pub updated_content: String,
    pub changes: Vec<LineChange>,
}

/// Parses a minimal subset of TOML into `section_name -> key -> raw_value`.
/// Handles comments outside quotes and multi-line `[...]` / `{...}` values.
pub fn parse_toml_sections(content: &str) -> BTreeMap<String, BTreeMap<String, String>> {
    let mut sections: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut current_section = String::new();
    let mut pending_key: Option<String> = None;
    let mut pending_val = String::new();
    let mut open_brackets: i32 = 0;
    let mut open_braces: i32 = 0;

    for raw_line in content.lines() {
        let stripped = strip_comment(raw_line).trim();
        if stripped.is_empty() {
            continue;
        }

        if let Some(key) = pending_key.take() {
            pending_val.push(' ');
            pending_val.push_str(stripped);
            update_delimiters(stripped, &mut open_brackets, &mut open_braces);
            if open_brackets <= 0 && open_braces <= 0 {
                sections
                    .entry(current_section.clone())
                    .or_default()
                    .insert(key, pending_val.trim().to_owned());
                pending_val.clear();
                open_brackets = 0;
                open_braces = 0;
            } else {
                pending_key = Some(key);
            }
            continue;
        }

        if stripped.starts_with('[') && stripped.ends_with(']') && !stripped.starts_with("[[") {
            current_section = stripped[1..stripped.len() - 1].trim().to_owned();
            sections.entry(current_section.clone()).or_default();
            continue;
        }
        if stripped.starts_with("[[") && stripped.ends_with("]]") {
            current_section = stripped[2..stripped.len() - 2].trim().to_owned();
            continue;
        }

        if let Some((k, v)) = stripped.split_once('=') {
            let key = k.trim().to_owned();
            let val = v.trim();
            open_brackets = 0;
            open_braces = 0;
            update_delimiters(val, &mut open_brackets, &mut open_braces);
            if open_brackets > 0 || open_braces > 0 {
                pending_key = Some(key);
                pending_val = val.to_owned();
            } else {
                sections
                    .entry(current_section.clone())
                    .or_default()
                    .insert(key, val.to_owned());
            }
        }
    }

    sections
}

fn strip_comment(line: &str) -> &str {
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;

    for (idx, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_double => escaped = true,
            '"' if !in_single => in_double = !in_double,
            '\'' if !in_double => in_single = !in_single,
            '#' if !in_double && !in_single => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn update_delimiters(text: &str, brackets: &mut i32, braces: &mut i32) {
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;

    for ch in text.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_double => escaped = true,
            '"' if !in_single => in_double = !in_double,
            '\'' if !in_double => in_single = !in_single,
            '[' if !in_double && !in_single => *brackets += 1,
            ']' if !in_double && !in_single => *brackets -= 1,
            '{' if !in_double && !in_single => *braces += 1,
            '}' if !in_double && !in_single => *braces -= 1,
            _ => {}
        }
    }
}

fn parse_string_literal(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let is_quoted = (trimmed.starts_with('"') && trimmed.ends_with('"'))
        || (trimmed.starts_with('\'') && trimmed.ends_with('\''));
    if trimmed.len() >= 2 && is_quoted {
        Some(trimmed[1..trimmed.len() - 1].to_owned())
    } else {
        None
    }
}

fn parse_inline_table(raw: &str) -> Option<BTreeMap<String, String>> {
    let trimmed = raw.trim();
    if !(trimmed.starts_with('{') && trimmed.ends_with('}')) {
        return None;
    }
    let inner = &trimmed[1..trimmed.len() - 1];
    let mut map = BTreeMap::new();
    for entry in split_top_level_commas(inner) {
        let entry = entry.trim();
        if entry.is_empty() {
            continue;
        }
        if let Some((k, v)) = entry.split_once('=') {
            map.insert(k.trim().to_owned(), v.trim().to_owned());
        }
    }
    Some(map)
}

fn split_top_level_commas(s: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    let mut depth = 0i32;

    for (idx, ch) in s.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_double => escaped = true,
            '"' if !in_single => in_double = !in_double,
            '\'' if !in_double => in_single = !in_single,
            '[' | '{' if !in_double && !in_single => depth += 1,
            ']' | '}' if !in_double && !in_single => depth -= 1,
            ',' if !in_double && !in_single && depth == 0 => {
                parts.push(&s[start..idx]);
                start = idx + 1;
            }
            _ => {}
        }
    }
    parts.push(&s[start..]);
    parts
}

fn is_non_empty_toml_value(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    if let Some(s) = parse_string_literal(trimmed) {
        return !s.trim().is_empty();
    }
    if trimmed.starts_with('[') && trimmed.ends_with(']') {
        let inner = trimmed[1..trimmed.len() - 1].trim();
        return !inner.is_empty();
    }
    true
}

fn resolve_package_field<'a>(
    pkg: &'a BTreeMap<String, String>,
    ws_pkg: &'a BTreeMap<String, String>,
    field: &str,
) -> Option<&'a str> {
    if let Some(direct) = pkg.get(field) {
        return Some(direct.as_str());
    }
    let dotted = format!("{field}.workspace");
    if pkg.get(&dotted).map(String::as_str) == Some("true") {
        return ws_pkg.get(field).map(String::as_str);
    }
    None
}

/// Extracts `[workspace.package].version` from root `Cargo.toml`.
pub fn workspace_version(root_toml: &str) -> Result<String, String> {
    let sections = parse_toml_sections(root_toml);
    let raw = sections
        .get("workspace.package")
        .and_then(|s| s.get("version"))
        .ok_or_else(|| "root Cargo.toml is missing [workspace.package].version".to_owned())?;
    let ver = parse_string_literal(raw)
        .ok_or_else(|| format!("invalid [workspace.package].version value: {raw}"))?;
    validate_semver(&ver)?;
    Ok(ver)
}

/// Validates all workspace manifest invariants. Returns the workspace version on success,
/// or a list of every violation found.
pub fn validate_workspace_manifests(
    root_toml: &str,
    member_manifests: &BTreeMap<String, String>,
) -> Result<String, Vec<String>> {
    let mut errors = Vec::new();
    let root_sections = parse_toml_sections(root_toml);
    let empty_map = BTreeMap::new();
    let ws_pkg = root_sections.get("workspace.package").unwrap_or(&empty_map);
    let ws_deps = root_sections
        .get("workspace.dependencies")
        .unwrap_or(&empty_map);

    let ws_version = match workspace_version(root_toml) {
        Ok(v) => v,
        Err(e) => {
            errors.push(e);
            String::new()
        }
    };

    // 1. Validate [workspace.dependencies] internal crate versions match workspace version.
    for &dep in INTERNAL_WORKSPACE_DEPS {
        match ws_deps.get(dep) {
            None => errors.push(format!(
                "root Cargo.toml [workspace.dependencies] is missing '{dep}'"
            )),
            Some(raw) => {
                let dep_ver = parse_inline_table(raw)
                    .and_then(|t| t.get("version").and_then(|v| parse_string_literal(v)))
                    .or_else(|| parse_string_literal(raw));
                match dep_ver {
                    None => errors.push(format!(
                        "root Cargo.toml [workspace.dependencies].{dep} is missing a version"
                    )),
                    Some(v) if !ws_version.is_empty() && v != ws_version => errors.push(format!(
                        "root Cargo.toml [workspace.dependencies].{dep} version '{v}' does not match workspace version '{ws_version}'"
                    )),
                    Some(_) => {}
                }
            }
        }
    }

    // 2. Validate publishable crates.
    for crate_info in PUBLISHABLE_CRATES {
        let Some(toml_src) = member_manifests.get(crate_info.name) else {
            errors.push(format!(
                "missing manifest content for publishable crate '{}'",
                crate_info.name
            ));
            continue;
        };
        let sections = parse_toml_sections(toml_src);
        let Some(pkg) = sections.get("package") else {
            errors.push(format!(
                "{}: missing [package] section",
                crate_info.manifest_rel_path
            ));
            continue;
        };

        let pkg_name = pkg.get("name").and_then(|v| parse_string_literal(v));
        if pkg_name.as_deref() != Some(crate_info.name) {
            errors.push(format!(
                "{}: expected package.name = '{}', got {:?}",
                crate_info.manifest_rel_path, crate_info.name, pkg_name
            ));
        }

        if pkg.get("publish").map(String::as_str) == Some("false") {
            errors.push(format!(
                "{}: publishable crate must not set publish = false",
                crate_info.manifest_rel_path
            ));
        }

        match resolve_package_field(pkg, ws_pkg, "version").and_then(parse_string_literal) {
            None => errors.push(format!(
                "{}: missing package.version",
                crate_info.manifest_rel_path
            )),
            Some(v) if !ws_version.is_empty() && v != ws_version => errors.push(format!(
                "{}: package.version '{v}' does not match workspace version '{ws_version}'",
                crate_info.manifest_rel_path
            )),
            Some(_) => {}
        }

        for &field in REQUIRED_METADATA_FIELDS {
            match resolve_package_field(pkg, ws_pkg, field) {
                Some(val) if is_non_empty_toml_value(val) => {}
                _ => errors.push(format!(
                    "{}: missing or empty required crates.io metadata field '{field}'",
                    crate_info.manifest_rel_path
                )),
            }
        }

        // Check for unversioned path dependencies in non-dev dependency tables.
        for (sec_name, entries) in &sections {
            let is_publish_dep_table = sec_name == "dependencies"
                || sec_name == "build-dependencies"
                || (sec_name.starts_with("target.")
                    && (sec_name.ends_with(".dependencies")
                        || sec_name.ends_with(".build-dependencies")));
            if !is_publish_dep_table {
                continue;
            }
            for (dep_key, dep_val) in entries {
                if let Some(table) = parse_inline_table(dep_val)
                    && table.contains_key("path")
                    && !table.contains_key("version")
                {
                    errors.push(format!(
                        "{}: [{sec_name}].{dep_key} uses a path dependency without a version",
                        crate_info.manifest_rel_path
                    ));
                }
            }
        }
    }

    // 3. Validate non-publishable crates have publish = false.
    for non_pub in NON_PUBLISHABLE_CRATES {
        let Some(toml_src) = member_manifests.get(non_pub.name) else {
            errors.push(format!(
                "missing manifest content for non-publishable crate '{}'",
                non_pub.name
            ));
            continue;
        };
        let sections = parse_toml_sections(toml_src);
        let Some(pkg) = sections.get("package") else {
            errors.push(format!(
                "{}: missing [package] section",
                non_pub.manifest_rel_path
            ));
            continue;
        };
        if pkg.get("publish").map(String::as_str) != Some("false") {
            errors.push(format!(
                "{}: non-publishable crate '{}' must set `publish = false`",
                non_pub.manifest_rel_path, non_pub.name
            ));
        }
    }

    if errors.is_empty() {
        Ok(ws_version)
    } else {
        Err(errors)
    }
}

/// Updates `[workspace.package].version` and internal `[workspace.dependencies]` versions
/// in root `Cargo.toml` without disturbing comments, blank lines, or unrelated entries.
pub fn bump_root_cargo_toml(content: &str, new_version: &str) -> Result<BumpPreview, String> {
    validate_semver(new_version)?;
    let old_version = workspace_version(content)?;

    let mut current_section = String::new();
    let mut updated_ws_pkg = false;
    let mut updated_deps: BTreeMap<&str, bool> = INTERNAL_WORKSPACE_DEPS
        .iter()
        .map(|&name| (name, false))
        .collect();
    let mut changes = Vec::new();
    let mut output = String::with_capacity(content.len() + 32);

    for (idx, segment) in content.split_inclusive('\n').enumerate() {
        let (line, newline) = if let Some(stripped) = segment.strip_suffix("\r\n") {
            (stripped, "\r\n")
        } else if let Some(stripped) = segment.strip_suffix('\n') {
            (stripped, "\n")
        } else {
            (segment, "")
        };

        let trimmed = strip_comment(line).trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') && !trimmed.starts_with("[[") {
            current_section = trimmed[1..trimmed.len() - 1].trim().to_owned();
            output.push_str(line);
            output.push_str(newline);
            continue;
        }

        let mut new_line = line.to_owned();
        if current_section == "workspace.package"
            && line_assigns_key(trimmed, "version")
            && let Some(replaced) = replace_version_assignment(line, new_version)
        {
            updated_ws_pkg = true;
            new_line = replaced;
        } else if current_section == "workspace.dependencies" {
            for &dep in INTERNAL_WORKSPACE_DEPS {
                if line_assigns_key(trimmed, dep)
                    && let Some(replaced) = replace_inline_table_version(line, new_version)
                {
                    updated_deps.insert(dep, true);
                    new_line = replaced;
                    break;
                }
            }
        }

        if new_line != line {
            changes.push(LineChange {
                line_number: idx + 1,
                before: line.to_owned(),
                after: new_line.clone(),
            });
        }
        output.push_str(&new_line);
        output.push_str(newline);
    }

    if !updated_ws_pkg {
        return Err("could not locate [workspace.package].version in root Cargo.toml".into());
    }
    for (dep, found) in updated_deps {
        if !found {
            return Err(format!(
                "could not locate version for '{dep}' in [workspace.dependencies]"
            ));
        }
    }

    Ok(BumpPreview {
        old_version,
        new_version: new_version.to_owned(),
        updated_content: output,
        changes,
    })
}

fn line_assigns_key(trimmed_without_comment: &str, key: &str) -> bool {
    let Some((lhs, _)) = trimmed_without_comment.split_once('=') else {
        return false;
    };
    lhs.trim() == key
}

fn replace_version_assignment(line: &str, new_version: &str) -> Option<String> {
    let code_end = strip_comment(line).len();
    let code = &line[..code_end];
    let eq_pos = code.find('=')?;
    let after_eq = &code[eq_pos + 1..];
    let first_quote = after_eq.find('"')?;
    let rest = &after_eq[first_quote + 1..];
    let second_quote = rest.find('"')?;

    let abs_start = eq_pos + 1 + first_quote + 1;
    let abs_end = abs_start + second_quote;

    let mut out = String::with_capacity(line.len() + new_version.len());
    out.push_str(&line[..abs_start]);
    out.push_str(new_version);
    out.push_str(&line[abs_end..]);
    Some(out)
}

fn replace_inline_table_version(line: &str, new_version: &str) -> Option<String> {
    let code_end = strip_comment(line).len();
    let code = &line[..code_end];
    let brace_start = code.find('{')?;
    let inner = &code[brace_start..];
    let ver_pos = find_version_key_in_inline_table(inner)?;
    let after_ver = &inner[ver_pos + "version".len()..];
    let eq_rel = after_ver.find('=')?;
    let after_eq = &after_ver[eq_rel + 1..];
    let first_quote = after_eq.find('"')?;
    let rest = &after_eq[first_quote + 1..];
    let second_quote = rest.find('"')?;

    let abs_start = brace_start + ver_pos + "version".len() + eq_rel + 1 + first_quote + 1;
    let abs_end = abs_start + second_quote;

    let mut out = String::with_capacity(line.len() + new_version.len());
    out.push_str(&line[..abs_start]);
    out.push_str(new_version);
    out.push_str(&line[abs_end..]);
    Some(out)
}

fn find_version_key_in_inline_table(inner: &str) -> Option<usize> {
    let bytes = inner.as_bytes();
    let mut i = 0;
    let mut in_double = false;
    let mut in_single = false;

    while i < bytes.len() {
        match bytes[i] {
            b'"' if !in_single => in_double = !in_double,
            b'\'' if !in_double => in_single = !in_single,
            _ if !in_double && !in_single && inner[i..].starts_with("version") => {
                let prev_ok = i == 0 || !is_ident_char(bytes[i - 1]);
                let after = i + "version".len();
                let next_ok = after < bytes.len() && !is_ident_char(bytes[after]);
                if prev_ok && next_ok {
                    // Ensure an '=' follows (ignoring whitespace)
                    let tail = inner[after..].trim_start();
                    if tail.starts_with('=') {
                        return Some(i);
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_root_toml() -> &'static str {
        r#"# Workspace root
[workspace]
resolver = "2"
members = [
    "crates/dldtool-core",
    "crates/dldtool-transport",
    "crates/dldtool-cli",
    "crates/dldtool-wasm",
    "xtask",
]

[workspace.package]
version = "1.0.0" # keep comment
edition = "2024"
license = "Apache-2.0"
repository = "https://github.com/W-Mai/dldtool-rs"
readme = "README.md"
rust-version = "1.85"
keywords = ["bes", "firmware", "flasher", "serial", "embedded"]

[workspace.dependencies]
dldtool-core = { version = "1.0.0", path = "crates/dldtool-core" } # core dep
dldtool-transport = { version = "1.0.0", path = "crates/dldtool-transport" }

[profile.release]
opt-level = "z"
"#
    }

    fn sample_members() -> BTreeMap<String, String> {
        let mut m = BTreeMap::new();
        m.insert(
            "dldtool-core".into(),
            r#"[package]
name = "dldtool-core"
version.workspace = true
edition.workspace = true
license.workspace = true
repository.workspace = true
readme.workspace = true
rust-version.workspace = true
keywords.workspace = true
categories = ["embedded", "hardware-support", "parser-implementations"]
description = "Core protocol"
"#
            .into(),
        );
        m.insert(
            "dldtool-transport".into(),
            r#"[package]
name = "dldtool-transport"
version.workspace = true
edition.workspace = true
license.workspace = true
repository.workspace = true
readme.workspace = true
rust-version.workspace = true
keywords.workspace = true
categories = ["asynchronous", "hardware-support", "wasm"]
description = "Transport"

[dependencies]
dldtool-core.workspace = true
"#
            .into(),
        );
        m.insert(
            "dldtool-cli".into(),
            r#"[package]
name = "dldtool-cli"
version.workspace = true
edition.workspace = true
license.workspace = true
repository.workspace = true
readme.workspace = true
rust-version.workspace = true
keywords.workspace = true
categories = ["command-line-utilities", "hardware-support", "embedded"]
description = "CLI"

[dependencies]
dldtool-core.workspace = true
dldtool-transport.workspace = true
"#
            .into(),
        );
        m.insert(
            "dldtool-wasm".into(),
            r#"[package]
name = "dldtool-wasm"
version.workspace = true
publish = false
"#
            .into(),
        );
        m.insert(
            "xtask".into(),
            r#"[package]
name = "xtask"
version.workspace = true
publish = false
"#
            .into(),
        );
        m
    }

    #[test]
    fn bumps_versions_and_preserves_comments_and_formatting() {
        let preview = bump_root_cargo_toml(sample_root_toml(), "1.2.3-rc.1").unwrap();
        assert_eq!(preview.old_version, "1.0.0");
        assert_eq!(preview.new_version, "1.2.3-rc.1");
        assert_eq!(preview.changes.len(), 3);
        assert!(
            preview
                .updated_content
                .contains("version = \"1.2.3-rc.1\" # keep comment")
        );
        assert!(preview.updated_content.contains(
            "dldtool-core = { version = \"1.2.3-rc.1\", path = \"crates/dldtool-core\" } # core dep"
        ));
        assert!(preview.updated_content.contains(
            "dldtool-transport = { version = \"1.2.3-rc.1\", path = \"crates/dldtool-transport\" }"
        ));
        assert!(preview.updated_content.contains("# Workspace root\n"));
        assert!(preview.updated_content.contains("opt-level = \"z\"\n"));
    }

    #[test]
    fn validates_clean_workspace_manifests() {
        let version = validate_workspace_manifests(sample_root_toml(), &sample_members()).unwrap();
        assert_eq!(version, "1.0.0");
    }

    #[test]
    fn catches_version_mismatch_in_workspace_deps() {
        let broken_root = sample_root_toml().replace(
            "dldtool-core = { version = \"1.0.0\"",
            "dldtool-core = { version = \"0.9.0\"",
        );
        let errs = validate_workspace_manifests(&broken_root, &sample_members()).unwrap_err();
        assert!(
            errs.iter()
                .any(|e| e.contains("does not match workspace version"))
        );
    }

    #[test]
    fn catches_missing_publish_false_on_non_publishable() {
        let mut members = sample_members();
        members.insert(
            "dldtool-wasm".into(),
            "[package]\nname = \"dldtool-wasm\"\nversion.workspace = true\n".into(),
        );
        let errs = validate_workspace_manifests(sample_root_toml(), &members).unwrap_err();
        assert!(errs.iter().any(|e| e.contains("publish = false")));
    }

    #[test]
    fn catches_unversioned_path_dependency_and_missing_metadata() {
        let mut members = sample_members();
        members.insert(
            "dldtool-transport".into(),
            r#"[package]
name = "dldtool-transport"
version.workspace = true
license.workspace = true
repository.workspace = true
readme.workspace = true
rust-version.workspace = true
keywords.workspace = true
description = "Transport"

[dependencies]
dldtool-core = { path = "../dldtool-core" }
"#
            .into(),
        );
        let errs = validate_workspace_manifests(sample_root_toml(), &members).unwrap_err();
        assert!(errs.iter().any(|e| e.contains("categories")));
        assert!(
            errs.iter()
                .any(|e| e.contains("path dependency without a version"))
        );
    }
}
