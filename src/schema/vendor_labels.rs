//! Runner labels of third-party runner vendors, read as the GitHub-hosted label they mirror, so
//! the GitHub rules (`windows-*`, `macos-*`, `-arm`) name their OS and architecture.
//!
//! Depot (depot.dev, "runner types"): `depot-ubuntu-24.04`, `depot-ubuntu-24.04-arm`, each with
//! an optional size (`-4` to `-64`), `depot-ubuntu-latest`; `depot-windows-2025` and
//! `depot-windows-2022`, with a size, and `depot-windows-latest` (Intel, so x64);
//! `depot-macos-15`, `depot-macos-26` and `depot-macos-latest` (Apple silicon, so Arm64).

/// The sizes Depot appends to a label: its CPU count.
const DEPOT_SIZES: [&str; 6] = ["2", "4", "8", "16", "32", "64"];

/// `label` as the GitHub-hosted label it mirrors: `depot-ubuntu-24.04-arm-16` reads as
/// `ubuntu-24.04-arm`. Any other label is returned as written.
pub(super) fn github_label(label: &str) -> String {
    let trimmed = label.trim();
    let lower = trimmed.to_ascii_lowercase();
    let Some(rest) = lower.strip_prefix("depot-") else {
        return label.to_string();
    };
    // A size comes off only when an OS and its version stay (`depot-macos-15` keeps its 15).
    match rest.rsplit_once('-') {
        Some((base, size)) if DEPOT_SIZES.contains(&size) && base.contains('-') => base.to_string(),
        _ => rest.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::github_label;

    #[test]
    fn depot_labels_read_as_github_hosted_ones() {
        for (label, github) in [
            ("depot-ubuntu-24.04", "ubuntu-24.04"),
            ("depot-ubuntu-24.04-16", "ubuntu-24.04"),
            ("depot-ubuntu-24.04-arm", "ubuntu-24.04-arm"),
            ("depot-ubuntu-24.04-arm-16", "ubuntu-24.04-arm"),
            ("depot-ubuntu-22.04-arm-64", "ubuntu-22.04-arm"),
            ("depot-ubuntu-latest", "ubuntu-latest"),
            ("depot-windows-2025", "windows-2025"),
            ("depot-windows-2022-8", "windows-2022"),
            ("depot-windows-latest", "windows-latest"),
            ("depot-macos-15", "macos-15"),
            ("depot-macos-26", "macos-26"),
            ("depot-macos-latest", "macos-latest"),
            ("ubuntu-latest", "ubuntu-latest"),
            ("self-hosted", "self-hosted"),
        ] {
            assert_eq!(github_label(label), github, "{label}");
        }
    }
}
