//! Runner labels of third-party runner vendors, read as the GitHub-hosted label they mirror, so
//! the GitHub rules (`windows-*`, `macos-*`, `-arm`) name their OS and architecture.
//!
//! Depot (depot.dev/docs/github-actions/runner-types, checked 5 Dec 2026): `depot-ubuntu-24.04`
//! and `depot-ubuntu-22.04`, each with an optional `-arm` and then an optional size (`-4` to
//! `-64`), and `depot-ubuntu-latest`; `depot-windows-2025` and `depot-windows-2022`, each with an
//! optional size, and `depot-windows-latest` (Intel, so x64); `depot-macos-15`, `depot-macos-26`
//! and `depot-macos-latest` (Apple silicon, so Arm64). Only these forms are read: any other
//! `depot-` label names no platform cigen can trust.

/// The sizes Depot appends to a label: its CPU count. Without one a runner has 2.
const DEPOT_SIZES: [&str; 5] = ["4", "8", "16", "32", "64"];
const DEPOT_UBUNTU: [&str; 2] = ["24.04", "22.04"];
const DEPOT_WINDOWS: [&str; 2] = ["2025", "2022"];
const DEPOT_MACOS: [&str; 3] = ["15", "26", "latest"];

/// `label` as the GitHub-hosted label it mirrors: `depot-ubuntu-24.04-arm-16` reads as
/// `ubuntu-24.04-arm`. `None` for a `depot-` label Depot doesn't document (`depot-macos-13`,
/// `depot-ubuntu-24.04-gpu`), whose platform cigen can't tell. Any other label is returned as
/// written.
pub(super) fn github_label(label: &str) -> Option<String> {
    let lower = label.trim().to_ascii_lowercase();
    // A runner label never has a `:` or `/`, so `depot-ubuntu:24.04` is an image.
    let Some(rest) = lower
        .strip_prefix("depot-")
        .filter(|_| !lower.contains([':', '/']))
    else {
        return Some(label.to_string());
    };
    let (os, version) = rest.split_once('-')?;
    let sized = |base: &str| match base.rsplit_once('-') {
        Some((base, size)) if DEPOT_SIZES.contains(&size) => base.to_string(),
        _ => base.to_string(),
    };
    let known = match os {
        "ubuntu" if version == "latest" => true,
        "ubuntu" => {
            let base = sized(version);
            let version = base.strip_suffix("-arm").unwrap_or(&base);
            DEPOT_UBUNTU.contains(&version)
        }
        "windows" if version == "latest" => true,
        "windows" => DEPOT_WINDOWS.contains(&sized(version).as_str()),
        "macos" => DEPOT_MACOS.contains(&version),
        _ => false,
    };
    known.then(|| {
        format!(
            "{os}-{}",
            if os == "macos" {
                version.to_string()
            } else {
                sized(version)
            }
        )
    })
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
            // Images, which a runner label never looks like.
            ("depot-ubuntu:24.04", "depot-ubuntu:24.04"),
            ("ghcr.io/x/depot-ubuntu", "ghcr.io/x/depot-ubuntu"),
        ] {
            assert_eq!(github_label(label).as_deref(), Some(github), "{label}");
        }
    }

    #[test]
    fn a_depot_label_depot_doesnt_document_reads_as_nothing() {
        for label in [
            "depot-macos-13",
            "depot-macos-15-8",
            "depot-ubuntu-24.04-gpu",
            "depot-ubuntu-24.04-2",
            "depot-ubuntu-20.04",
            "depot-ubuntu-latest-8",
            "depot-windows-2019",
            "depot-linux",
            "depot-",
        ] {
            assert_eq!(github_label(label), None, "{label}");
        }
    }
}
