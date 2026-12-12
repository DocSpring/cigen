//! Whether a job runs only on GitHub-hosted Windows runners, whose git config the planner
//! assumes (`crate::planning::HOSTED_WINDOWS_CHECKOUT`) to hash the job as the runner will.
use super::github_matrix::{fill_matrix, matrix_entries};
use super::runner_os::labels;
use serde_yaml::{Mapping, Value};

/// Whether every run of a job is on a GitHub-hosted Windows runner (`windows-latest`,
/// `windows-2025`, `windows-11-arm`): one such label, filled in from each entry of its
/// `strategy.matrix`, and no container. Those runners check out with the git config
/// `crate::planning::HOSTED_WINDOWS_CHECKOUT` names; a self-hosted or larger runner's config is
/// its owner's, so it isn't one.
pub fn hosted_windows(
    runs_on: Option<&Value>,
    image: &str,
    container: bool,
    strategy: Option<&Value>,
) -> bool {
    // A runner group holds self-hosted or larger runners, whose git config is their owner's.
    if container || runs_on.is_some_and(|runs_on| runs_on.get("group").is_some()) {
        return false;
    }
    let entries = strategy
        .and_then(|strategy| strategy.get("matrix"))
        .and_then(matrix_entries)
        .unwrap_or_else(|| vec![Mapping::new()]);
    let runner = runs_on.map_or_else(|| vec![image.to_string()], labels);
    entries.iter().all(|entry| {
        matches!(fill_matrix(&runner, entry).as_slice(), [label] if hosted_windows_label(label))
    })
}

/// Whether `label` names a GitHub-hosted Windows image.
fn hosted_windows_label(label: &str) -> bool {
    let lower = label.trim().to_ascii_lowercase();
    let Some(version) = lower.strip_prefix("windows-") else {
        return false;
    };
    version == "latest"
        || version == "11-arm"
        || (version.len() == 4 && version.bytes().all(|byte| byte.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only GitHub's own Windows images count as hosted: a self-hosted runner's git config is
    /// its owner's, and a Depot or larger runner's image isn't GitHub's.
    #[test]
    fn only_github_hosted_windows_labels_are_hosted_windows() {
        let parse = |text: &str| serde_yaml::from_str::<Value>(text).unwrap();
        let hosted = |runs_on: &str, strategy: Option<&str>| {
            hosted_windows(
                Some(&parse(runs_on)),
                "",
                false,
                strategy.map(parse).as_ref(),
            )
        };
        for label in [
            "windows-latest",
            "windows-2022",
            "windows-2025",
            "windows-11-arm",
        ] {
            assert!(hosted(label, None), "{label}");
        }
        for runs_on in [
            "[self-hosted, windows]",
            "[windows-latest, gpu]",
            "depot-windows-2022",
            "windows-latest-8-cores",
            "ubuntu-latest",
            "${{ vars.RUNNER }}",
        ] {
            assert!(!hosted(runs_on, None), "{runs_on}");
        }
        let matrix = |oses: &str| format!("matrix:\n  os: {oses}");
        assert!(hosted(
            "${{ matrix.os }}",
            Some(&matrix("[windows-latest, windows-2022]"))
        ));
        assert!(!hosted(
            "${{ matrix.os }}",
            Some(&matrix("[windows-latest, ubuntu-latest]"))
        ));
        for group in [
            "{ group: windows-runners, labels: [windows-latest] }",
            "{ group: windows-runners, labels: windows-2025 }",
            "{ group: windows-runners }",
        ] {
            assert!(!hosted(group, None), "{group}");
        }
        assert!(!hosted_windows(
            Some(&parse("windows-latest")),
            "",
            true,
            None
        ));
    }
}
