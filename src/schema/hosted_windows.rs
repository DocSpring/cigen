//! Whether a job runs only on GitHub-hosted Windows runners, whose git config the planner
//! assumes (`crate::planning::HOSTED_WINDOWS_CHECKOUT`) to hash the job as the runner will, or
//! only on GitHub-hosted macOS runners, which have GNU tar as `gtar`.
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
    hosted_only(runs_on, image, container, strategy, hosted_windows_label)
}

/// Whether every run of a job is on a GitHub-hosted macOS runner (`macos-latest`, `macos-15`,
/// `macos-14-large`, `macos-15-intel`): one such label, filled in from each entry of its
/// `strategy.matrix`, and no container. A self-hosted Mac's tools and folders are its owner's,
/// so it isn't one.
pub fn hosted_macos(
    runs_on: Option<&Value>,
    image: &str,
    container: bool,
    strategy: Option<&Value>,
) -> bool {
    hosted_only(runs_on, image, container, strategy, hosted_macos_label)
}

/// Whether every run of a job is on a GitHub-hosted Linux runner (`ubuntu-latest`,
/// `ubuntu-24.04`, `ubuntu-24.04-arm`): one such label, filled in from each entry of its
/// `strategy.matrix`, and no container. Its workspace (`/home/runner/work/<repo>/<repo>`) is three
/// folders under its home, so an entry it saves under `~/` lands where a Windows or macOS job
/// reads it. A self-hosted or vendor runner's layout is its owner's, so it isn't one.
pub fn hosted_linux(
    runs_on: Option<&Value>,
    image: &str,
    container: bool,
    strategy: Option<&Value>,
) -> bool {
    hosted_only(runs_on, image, container, strategy, hosted_linux_label)
}

/// Whether every run of a job is on a GitHub-hosted runner, Linux, Windows or macOS: one such
/// label, filled in from each entry of its `strategy.matrix`, and no container. Each job gets a
/// new machine, so nothing an earlier job left in `/tmp` is there; a self-hosted or larger
/// runner, a group or an expression may be a machine that ran other jobs (#605).
pub fn hosted(
    runs_on: Option<&Value>,
    image: &str,
    container: bool,
    strategy: Option<&Value>,
) -> bool {
    hosted_only(runs_on, image, container, strategy, |label| {
        hosted_linux_label(label) || hosted_macos_label(label) || hosted_windows_label(label)
    })
}

/// Whether every run of a job is on one label `hosted` accepts, and not in a container.
fn hosted_only(
    runs_on: Option<&Value>,
    image: &str,
    container: bool,
    strategy: Option<&Value>,
    hosted: fn(&str) -> bool,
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
    entries
        .iter()
        .all(|entry| matches!(fill_matrix(&runner, entry).as_slice(), [label] if hosted(label)))
}

/// Whether `label` names a GitHub-hosted Linux image: `ubuntu-latest` or `ubuntu-<yy.mm>`, with
/// `-arm` for GitHub's Arm64 images.
pub(super) fn hosted_linux_label(label: &str) -> bool {
    let lower = label.trim().to_ascii_lowercase();
    let Some(rest) = lower.strip_prefix("ubuntu-") else {
        return false;
    };
    let image = rest.strip_suffix("-arm").unwrap_or(rest);
    image == "latest"
        || image.split_once('.').is_some_and(|(year, month)| {
            [year, month]
                .iter()
                .all(|part| part.len() == 2 && part.bytes().all(|byte| byte.is_ascii_digit()))
        })
}

/// Whether `label` names a GitHub-hosted macOS image: `macos-latest` or `macos-<version>`, with
/// the `-large`, `-xlarge` or `-intel` of GitHub's larger and Intel images, which are its own.
pub(super) fn hosted_macos_label(label: &str) -> bool {
    let lower = label.trim().to_ascii_lowercase();
    let Some(rest) = lower.strip_prefix("macos-") else {
        return false;
    };
    let image = ["-large", "-xlarge", "-intel"]
        .iter()
        .find_map(|size| rest.strip_suffix(size))
        .unwrap_or(rest);
    image == "latest" || (!image.is_empty() && image.bytes().all(|byte| byte.is_ascii_digit()))
}

/// Whether `label` names a GitHub-hosted Windows image.
pub(super) fn hosted_windows_label(label: &str) -> bool {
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

    /// Only GitHub's own macOS images count as hosted: a self-hosted Mac may lack `gtar`.
    #[test]
    fn only_github_hosted_macos_labels_are_hosted_macos() {
        let parse = |text: &str| serde_yaml::from_str::<Value>(text).unwrap();
        let hosted = |runs_on: &str, strategy: Option<&str>| {
            hosted_macos(
                Some(&parse(runs_on)),
                "",
                false,
                strategy.map(parse).as_ref(),
            )
        };
        for label in [
            "macos-latest",
            "macos-15",
            "macOS-14",
            "macos-14-large",
            "macos-15-xlarge",
            "macos-15-intel",
        ] {
            assert!(hosted(label, None), "{label}");
        }
        for runs_on in [
            "macos",
            "macos-",
            "macos-15-arm64",
            "[self-hosted, macOS]",
            "[macos-15, gpu]",
            "ubuntu-latest",
            "windows-latest",
            "{group: macs}",
        ] {
            assert!(!hosted(runs_on, None), "{runs_on}");
        }
        assert!(hosted(
            "${{ matrix.os }}",
            Some("{matrix: {os: [macos-14, macos-15]}}")
        ));
        assert!(!hosted(
            "${{ matrix.os }}",
            Some("{matrix: {os: [macos-15, ubuntu-latest]}}")
        ));
        assert!(!hosted_macos(Some(&parse("macos-15")), "", true, None));
    }

    /// Only GitHub's own Linux images count as hosted: a self-hosted runner's workspace is
    /// elsewhere under its home.
    #[test]
    fn only_github_hosted_linux_labels_are_hosted_linux() {
        let parse = |text: &str| serde_yaml::from_str::<Value>(text).unwrap();
        let hosted = |runs_on: &str| hosted_linux(Some(&parse(runs_on)), "", false, None);
        for label in [
            "ubuntu-latest",
            "ubuntu-24.04",
            "Ubuntu-22.04",
            "ubuntu-24.04-arm",
        ] {
            assert!(hosted(label), "{label}");
        }
        for runs_on in [
            "ubuntu",
            "ubuntu-24",
            "ubuntu-24.04-large",
            "[self-hosted, linux]",
            "[ubuntu-latest, gpu]",
            "{group: linux-big}",
            "${{ vars.RUNNER }}",
            "depot-ubuntu-24.04",
            "linux",
        ] {
            assert!(!hosted(runs_on), "{runs_on}");
        }
        assert!(!hosted_linux(Some(&parse("ubuntu-latest")), "", true, None));
    }
}
