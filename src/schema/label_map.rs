//! `github: { runner_labels }` (#1107): the platform a runner label runs on, for a label that
//! doesn't fix an architecture (`macos-latest`, a self-hosted pool's own name). A job, or an
//! instance of a split matrix, whose every run is on one mapped label is planned as that
//! platform, as if it stated `runner_platform`, and its first step checks the platform. Anything
//! else (an unmapped label, a mapping without an architecture, a matrix mixing a mapped label
//! with others) leaves the job as it was: it checks its own pass in the job.
use super::github_matrix::{fill_matrix, matrix_entries};
use super::platform::{STATED_PLATFORMS, labels_arch, labels_fix_arch, parse_stated};
use super::runner_os::labels;
use super::{Platform, RunnerOs};
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;

/// The mapped platform's text (`macos-arm64`) for a job whose every run is on one label of
/// `map`, mapped to a platform with an architecture, where that label doesn't fix one itself.
/// `None` otherwise.
pub fn mapped_platform(
    map: &BTreeMap<String, String>,
    runs_on: Option<&Value>,
    image: &str,
    strategy: Option<&Value>,
) -> Option<String> {
    if map.is_empty() || runs_on.is_some_and(|runs_on| runs_on.get("group").is_some()) {
        return None;
    }
    let entries = strategy
        .and_then(|strategy| strategy.get("matrix"))
        .and_then(matrix_entries)
        .unwrap_or_else(|| vec![Mapping::new()]);
    let runner = runs_on.map_or_else(|| vec![image.to_string()], labels);
    let mut mapped: Option<&String> = None;
    for entry in &entries {
        let [label] = fill_matrix(&runner, entry).try_into().ok()?;
        if labels_fix_arch(std::slice::from_ref(&label), false) {
            return None;
        }
        let (_, value) = map
            .iter()
            .find(|(key, _)| key.trim().eq_ignore_ascii_case(label.trim()))?;
        parse_stated(value)?.arch?;
        if mapped.is_some_and(|seen| seen != value) {
            return None;
        }
        mapped = Some(value);
    }
    mapped.cloned()
}

/// What's wrong with mapping `label` to `value`, as a message and what to do about it: a value
/// that isn't a platform, an OS other than the one a GitHub label names, or an architecture
/// other than the one the label already fixes.
pub fn mapping_error(label: &str, value: &str) -> Option<(String, String)> {
    let Some(platform) = parse_stated(value) else {
        return Some((
            format!("`github.runner_labels` maps `{label}` to `{value}`, which isn't a platform"),
            format!("Use one of {STATED_PLATFORMS}, such as `macos-arm64`."),
        ));
    };
    if let Some(os) = label_os(label)
        && os != platform.os
    {
        return Some((
            format!(
                "`github.runner_labels` maps `{label}` to `{value}`, but GitHub runs `{label}` on {}",
                os.name()
            ),
            format!(
                "Map it to {} with its architecture (such as `{}-arm64`), or remove it.",
                os.name(),
                os.stated_name()
            ),
        ));
    }
    let labels = [label.to_string()];
    if labels_fix_arch(&labels, false)
        && let (Some(fixed), Some(stated)) = (labels_arch(&labels), platform.arch)
        && fixed != stated
    {
        let fixed = Platform {
            os: platform.os,
            arch: Some(fixed),
        };
        return Some((
            format!(
                "`github.runner_labels` maps `{label}` to `{value}`, but `{label}` already runs on {}",
                fixed.name()
            ),
            format!(
                "Remove `{label}` from `runner_labels`: its label fixes its platform, and the planner plans it already."
            ),
        ));
    }
    None
}

/// The OS GitHub runs a label on, where its name says: one of GitHub's own images, or a larger
/// runner named after one (`ubuntu-24.04-8core`). `None` for a name its owner chose freely.
fn label_os(label: &str) -> Option<RunnerOs> {
    let lower = label.trim().to_ascii_lowercase();
    if lower.starts_with("ubuntu-") {
        Some(RunnerOs::Linux)
    } else if lower.starts_with("macos-") {
        Some(RunnerOs::MacOs)
    } else if lower.starts_with("windows-") {
        Some(RunnerOs::Windows)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        (pairs.iter())
            .map(|(label, value)| (label.to_string(), value.to_string()))
            .collect()
    }

    fn mapped(
        map: &BTreeMap<String, String>,
        runs_on: &str,
        strategy: Option<&str>,
    ) -> Option<String> {
        let parse = |text: &str| serde_yaml::from_str::<Value>(text).unwrap();
        mapped_platform(map, Some(&parse(runs_on)), "", strategy.map(parse).as_ref())
    }

    #[test]
    fn only_runs_all_on_one_mapped_label_take_the_mapping() {
        let labels = map(&[
            ("macos-latest", "macos-arm64"),
            ("my-pool", "linux-x64"),
            ("bare", "linux"),
        ]);
        let arm = Some("macos-arm64".to_string());
        assert_eq!(mapped(&labels, "macos-latest", None), arm);
        assert_eq!(mapped(&labels, "MacOS-Latest", None), arm);
        assert_eq!(mapped(&labels, "my-pool", None), Some("linux-x64".into()));
        // A mapping without an architecture plans nothing.
        assert_eq!(mapped(&labels, "bare", None), None);
        // An unmapped label, a label set, a group and a label that fixes its own architecture.
        assert_eq!(mapped(&labels, "macos-15-large", None), None);
        assert_eq!(mapped(&labels, "[self-hosted, my-pool]", None), None);
        assert_eq!(
            mapped(&labels, "{ group: big, labels: [my-pool] }", None),
            None
        );
        assert_eq!(
            mapped(&map(&[("macos-15", "macos-arm64")]), "macos-15", None),
            None
        );
        // A matrix: every entry on the one mapped label, or nothing.
        let matrix = |os: &str| format!("matrix:\n  os: {os}");
        assert_eq!(
            mapped(&labels, "${{ matrix.os }}", Some(&matrix("[macos-latest]"))),
            arm
        );
        for os in [
            "[macos-latest, macos-15]",
            "[macos-latest, my-pool]",
            "[macos-latest, ubuntu-latest]",
        ] {
            assert_eq!(
                mapped(&labels, "${{ matrix.os }}", Some(&matrix(os))),
                None,
                "{os}"
            );
        }
    }

    #[test]
    fn a_mapping_cigen_can_tell_is_wrong_is_an_error() {
        assert!(mapping_error("macos-latest", "macos-arm64").is_none());
        assert!(mapping_error("macos-latest", "macos-x64").is_none());
        assert!(mapping_error("macos-latest", "macos").is_none());
        assert!(mapping_error("my-pool", "windows-arm64").is_none());
        assert!(mapping_error("ubuntu-24.04-arm", "linux-arm64").is_none());
        let message = |label, value| mapping_error(label, value).unwrap().0;
        assert!(message("macos-latest", "arm").contains("isn't a platform"));
        assert!(message("macos-latest", "linux-arm64").contains("on macOS"));
        assert!(message("ubuntu-24.04-8core", "windows-x64").contains("on Linux"));
        assert!(message("ubuntu-24.04-arm", "linux-x64").contains("Linux Arm64"));
    }
}
