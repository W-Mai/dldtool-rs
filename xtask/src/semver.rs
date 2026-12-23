//! Strict SemVer 2.0.0 validation for release version bumping.

/// Validates a string against the SemVer 2.0.0 grammar:
/// `MAJOR.MINOR.PATCH[-prerelease][+build]`.
pub fn validate_semver(input: &str) -> Result<(), String> {
    if input.is_empty() {
        return Err("version string cannot be empty".into());
    }
    if input.bytes().any(|b| b.is_ascii_whitespace()) {
        return Err(format!("version '{input}' must not contain whitespace"));
    }

    let (without_build, build) = match input.split_once('+') {
        Some((left, right)) => (left, Some(right)),
        None => (input, None),
    };

    let (core, prerelease) = match without_build.split_once('-') {
        Some((left, right)) => (left, Some(right)),
        None => (without_build, None),
    };

    let parts: Vec<&str> = core.split('.').collect();
    if parts.len() != 3 {
        return Err(format!(
            "version '{input}' must have MAJOR.MINOR.PATCH components"
        ));
    }
    for (label, part) in ["major", "minor", "patch"].into_iter().zip(parts) {
        validate_numeric_ident(part, label, input)?;
    }

    if let Some(pre) = prerelease {
        if pre.is_empty() {
            return Err(format!("version '{input}' has an empty prerelease suffix"));
        }
        for ident in pre.split('.') {
            if ident.is_empty() {
                return Err(format!(
                    "version '{input}' contains an empty prerelease identifier"
                ));
            }
            if !ident
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            {
                return Err(format!(
                    "version '{input}' has invalid characters in prerelease identifier '{ident}'"
                ));
            }
            if ident.bytes().all(|b| b.is_ascii_digit())
                && ident.len() > 1
                && ident.starts_with('0')
            {
                return Err(format!(
                    "version '{input}' has leading zero in numeric prerelease identifier '{ident}'"
                ));
            }
        }
    }

    if let Some(build_meta) = build {
        if build_meta.is_empty() {
            return Err(format!(
                "version '{input}' has an empty build metadata suffix"
            ));
        }
        for ident in build_meta.split('.') {
            if ident.is_empty() {
                return Err(format!(
                    "version '{input}' contains an empty build metadata identifier"
                ));
            }
            if !ident
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            {
                return Err(format!(
                    "version '{input}' has invalid characters in build metadata identifier '{ident}'"
                ));
            }
        }
    }

    Ok(())
}

fn validate_numeric_ident(part: &str, label: &str, full: &str) -> Result<(), String> {
    if part.is_empty() {
        return Err(format!("version '{full}' has an empty {label} component"));
    }
    if !part.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!(
            "version '{full}' has non-numeric {label} component '{part}'"
        ));
    }
    if part.len() > 1 && part.starts_with('0') {
        return Err(format!(
            "version '{full}' has leading zero in {label} component '{part}'"
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::validate_semver;

    #[test]
    fn accepts_valid_semver_versions() {
        for valid in [
            "0.0.0",
            "1.0.0",
            "1.0.1",
            "12.34.56",
            "1.0.0-alpha",
            "1.0.0-alpha.1",
            "1.0.0-0.3.7",
            "1.0.0-x.7.z.92",
            "1.0.0-x-y-z.--",
            "1.0.0+20130313144700",
            "1.0.0-beta+exp.sha.5114f85",
            "1.0.0+21AF26D3----117B344092BD",
            "1.0.0-rc.1+001",
        ] {
            assert!(
                validate_semver(valid).is_ok(),
                "expected valid semver: {valid}"
            );
        }
    }

    #[test]
    fn rejects_invalid_semver_versions() {
        for invalid in [
            "",
            "v1.0.0",
            "1",
            "1.0",
            "1.0.0.0",
            "01.0.0",
            "1.02.0",
            "1.0.03",
            "1.0.0-",
            "1.0.0+",
            "1.0.0-alpha..1",
            "1.0.0-01",
            "1.0.0+build..1",
            "1.0.0-alpha_1",
            "1.0.0+build_1",
            " 1.0.0",
            "1.0.0 ",
            "1.0.0+a+b",
        ] {
            assert!(
                validate_semver(invalid).is_err(),
                "expected invalid semver: {invalid}"
            );
        }
    }
}
