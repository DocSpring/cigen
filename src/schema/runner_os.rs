//! The platform (OS, and architecture where the labels say) a GitHub job runs on, for each of
//! its runs: one, or one per entry of its `strategy.matrix`. The GitHub provider decides with it
//! whether a job can run the cigen an install job built (`can_run_build`), and whether the
//! planner can hash it; `cigen replay` counts the runs that always run with it.
use super::github_matrix::{fill_matrix, matrix_entries};
use super::is_container_image;
use super::platform::{Arch, Platform, labels_arch};
use serde_yaml::{Mapping, Value};

/// A runner's operating system.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunnerOs {
    Linux,
    MacOs,
    Windows,
}

impl RunnerOs {
    pub fn name(self) -> &'static str {
        match self {
            RunnerOs::Linux => "Linux",
            RunnerOs::MacOs => "macOS",
            RunnerOs::Windows => "Windows",
        }
    }
}

/// The OS of each run of a job on GitHub: `runner_platforms` without the architecture.
pub fn runner_oses(
    runs_on: Option<&Value>,
    image: &str,
    container: bool,
    strategy: Option<&Value>,
) -> Vec<Option<RunnerOs>> {
    runner_platforms(runs_on, image, container, strategy)
        .into_iter()
        .map(|platform| platform.map(|platform| platform.os))
        .collect()
}

/// The platform of each run of a job on GitHub, from its `runs-on` (a label, a list of labels,
/// or a group with `labels:`) or else its `image`, with `${{ matrix.<key> }}` filled in from each
/// entry of its `strategy.matrix` when the matrix lists them. A job with a `container:`, or whose
/// image is a container image, runs on Linux (on `ubuntu-latest`, x64, without a `runs-on`).
/// Labels name the OS: `windows-*` or `windows`, `macos-*` or `macos`; any other labels
/// (`ubuntu-latest`, `self-hosted`, a group without labels) count as Linux. A runner vendor's
/// label reads as the GitHub-hosted label it mirrors (`depot-windows-2025`,
/// [`super::vendor_labels`]). `None` for a run whose labels, or whose group without labels,
/// still hold an expression (`${{ inputs.runner }}`, `${{ vars.GROUP }}`, or `${{ matrix.os }}`
/// with a matrix built from an expression), a container job's included: it runs on Linux, but
/// cigen can't tell the architecture.
pub fn runner_platforms(
    runs_on: Option<&Value>,
    image: &str,
    container: bool,
    strategy: Option<&Value>,
) -> Vec<Option<Platform>> {
    let entries = strategy
        .and_then(|strategy| strategy.get("matrix"))
        .and_then(matrix_entries)
        .unwrap_or_else(|| vec![Mapping::new()]);
    let runner = runs_on.map_or_else(|| vec![image.to_string()], labels);
    entries
        .iter()
        .map(|entry| {
            // A vendor label cigen doesn't know names no platform it can trust.
            let labels: Vec<String> = fill_matrix(&runner, entry)
                .iter()
                .map(|label| super::vendor_labels::github_label(label))
                .collect::<Option<_>>()?;
            let container_image = runs_on.is_none()
                && labels
                    .iter()
                    .all(|image| image.trim().is_empty() || is_container_image(image));
            if container_image {
                Some(Platform {
                    os: RunnerOs::Linux,
                    arch: Some(Arch::X64),
                })
            } else if container {
                // A container runs on Linux, but on a runner an expression still picks, on an
                // architecture cigen can't tell: unresolved, like the runner itself.
                if labels.iter().any(|label| label.contains("${{")) {
                    return None;
                }
                let arch = runs_on.and_then(|_| labels_arch(&labels));
                let arch = if runs_on.is_none() {
                    Some(Arch::X64)
                } else {
                    arch
                };
                Some(Platform {
                    os: RunnerOs::Linux,
                    arch,
                })
            } else {
                let os = labels_os(&labels)?;
                Some(Platform {
                    os,
                    arch: labels_arch(&labels),
                })
            }
        })
        .collect()
}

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
    if container {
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

/// The OS some runner labels name, or `None` while one is still an expression.
fn labels_os(labels: &[String]) -> Option<RunnerOs> {
    if labels.iter().any(|label| label.contains("${{")) {
        return None;
    }
    let names = |os: &str| {
        labels
            .iter()
            .any(|label| label.trim().to_ascii_lowercase().starts_with(os))
    };
    Some(if names("windows") {
        RunnerOs::Windows
    } else if names("macos") {
        RunnerOs::MacOs
    } else {
        RunnerOs::Linux
    })
}

/// The labels of a `runs-on`: a label, a list of them (`[self-hosted, windows]`), or a mapping
/// with `labels:` (and maybe `group:`). A group with no labels whose name is still an expression
/// (`${{ vars.GROUP }}`) stands in for them, so it stays unresolved unless a matrix fills it in.
pub fn labels(runs_on: &Value) -> Vec<String> {
    match runs_on {
        Value::String(label) => vec![label.clone()],
        Value::Sequence(items) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
        Value::Mapping(map) => {
            let listed = map.get("labels").map(labels).unwrap_or_default();
            match map.get("group") {
                // `labels: []` names no more than no `labels:` does.
                Some(Value::String(group)) if listed.is_empty() && group.contains("${{") => {
                    vec![group.clone()]
                }
                _ => listed,
            }
        }
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn oses(runs_on: Option<&str>, image: &str, strategy: Option<&str>) -> Vec<Option<RunnerOs>> {
        let parse = |text: &str| serde_yaml::from_str::<Value>(text).unwrap();
        runner_oses(
            runs_on.map(parse).as_ref(),
            image,
            false,
            strategy.map(parse).as_ref(),
        )
    }

    use RunnerOs::{Linux, MacOs, Windows};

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
        assert!(!hosted_windows(
            Some(&parse("windows-latest")),
            "",
            true,
            None
        ));
    }

    #[test]
    fn depot_labels_name_their_platform() {
        use super::super::platform::Arch::{Arm64, X64};
        let platform = |runs_on: &str| {
            let runs_on = Value::String(runs_on.into());
            runner_platforms(Some(&runs_on), "", false, None)[0].unwrap()
        };
        for (label, os, arch) in [
            ("depot-ubuntu-24.04", Linux, X64),
            ("depot-ubuntu-24.04-16", Linux, X64),
            ("depot-ubuntu-24.04-arm", Linux, Arm64),
            ("depot-ubuntu-24.04-arm-16", Linux, Arm64),
            ("depot-ubuntu-latest", Linux, X64),
            ("depot-windows-2025", Windows, X64),
            ("depot-windows-2022-8", Windows, X64),
            ("depot-windows-latest", Windows, X64),
            ("depot-macos-15", MacOs, Arm64),
            ("depot-macos-26", MacOs, Arm64),
            ("depot-macos-latest", MacOs, Arm64),
        ] {
            let platform = platform(label);
            assert_eq!((platform.os, platform.arch), (os, Some(arch)), "{label}");
        }
    }

    /// A `depot-` label Depot doesn't document names no platform cigen can trust, so the run
    /// can't be told: it always runs, and never takes the install job's build.
    #[test]
    fn an_undocumented_depot_label_is_unresolved() {
        for label in [
            "depot-macos-13",
            "depot-ubuntu-24.04-gpu",
            "depot-ubuntu-24.04-2",
            "depot-windows-2019",
            "depot-ubuntu-latest-8",
            "depot-",
        ] {
            let runs_on = Value::String(label.into());
            assert_eq!(
                runner_platforms(Some(&runs_on), "", false, None),
                [None],
                "{label}"
            );
            assert_eq!(
                runner_platforms(None, label, false, None),
                [None],
                "image: {label}"
            );
            assert_eq!(
                runner_platforms(Some(&runs_on), "", true, None),
                [None],
                "container on {label}"
            );
        }
        // An image named like Depot is still an image, run in a container on Linux.
        for image in [
            "depot-ubuntu:24.04",
            "depot/ubuntu",
            "ghcr.io/x/depot-ubuntu",
        ] {
            assert_eq!(oses(None, image, None), [Some(Linux)], "{image}");
        }
    }

    #[test]
    fn labels_and_images_name_the_os() {
        assert_eq!(oses(None, "windows-latest", None), [Some(Windows)]);
        assert_eq!(oses(None, "windows-11-arm", None), [Some(Windows)]);
        assert_eq!(oses(None, "macos-15", None), [Some(MacOs)]);
        assert_eq!(oses(None, "ubuntu-latest", None), [Some(Linux)]);
        assert_eq!(oses(None, "", None), [Some(Linux)]);
        assert_eq!(oses(None, "rust:latest", None), [Some(Linux)]);
        assert_eq!(
            oses(Some("windows-2022"), "rust:latest", None),
            [Some(Windows)]
        );
        assert_eq!(
            oses(Some("[self-hosted, Windows, X64]"), "", None),
            [Some(Windows)]
        );
        assert_eq!(oses(Some("[self-hosted, macOS]"), "", None), [Some(MacOs)]);
        assert_eq!(oses(Some("[self-hosted, gpu]"), "", None), [Some(Linux)]);
        assert_eq!(
            oses(Some("{group: big, labels: [windows-latest]}"), "", None),
            [Some(Windows)]
        );
        // A group without labels names no OS.
        assert_eq!(oses(Some("{group: big}"), "", None), [Some(Linux)]);
        // A group that is still an expression could be any runner, with or without `labels: []`.
        assert_eq!(oses(Some("{group: '${{ vars.GROUP }}'}"), "", None), [None]);
        assert_eq!(
            oses(Some("{group: '${{ vars.GROUP }}', labels: []}"), "", None),
            [None]
        );
        assert_eq!(
            oses(
                Some("{group: '${{ vars.GROUP }}', labels: [macos-15]}"),
                "",
                None
            ),
            [Some(MacOs)]
        );
        let groups = Some("matrix:\n  group: [big, small]");
        assert_eq!(
            oses(Some("{group: '${{ matrix.group }}'}"), "", groups),
            [Some(Linux), Some(Linux)]
        );
        assert_eq!(
            runner_oses(None, "windows-latest", true, None),
            [Some(Linux)],
            "a container job runs on Linux"
        );
    }

    #[test]
    fn a_matrix_runner_is_resolved_per_entry() {
        let matrix = Some("matrix:\n  os: [ubuntu-latest, windows-latest, macos-15]");
        let expected = [Some(Linux), Some(Windows), Some(MacOs)];
        assert_eq!(oses(None, "${{ matrix.os }}", matrix), expected);
        assert_eq!(oses(Some("${{ matrix.os }}"), "", matrix), expected);
        assert_eq!(oses(Some("${{matrix.os}}"), "", matrix), expected);
        // Contexts ignore case, and a key can be indexed.
        assert_eq!(oses(Some("${{ matrix.OS }}"), "", matrix), expected);
        assert_eq!(oses(Some("${{ matrix['os'] }}"), "", matrix), expected);
        assert_eq!(oses(Some("${{ matrix[\"os\"] }}"), "", matrix), expected);
        // A list of labels as a matrix value.
        let lists = Some("matrix:\n  runner: [[self-hosted, windows], [self-hosted, linux]]");
        assert_eq!(
            oses(Some("${{ matrix.runner }}"), "", lists),
            [Some(Windows), Some(Linux)]
        );
        let include =
            Some("matrix:\n  include:\n    - os: windows-latest\n    - os: ubuntu-latest");
        assert_eq!(
            oses(None, "${{ matrix.os }}", include),
            [Some(Windows), Some(Linux)]
        );
    }

    #[test]
    fn a_nested_matrix_key_is_resolved_per_entry() {
        // pydantic's shape: each entry's runner under `platform`.
        let matrix = Some(
            "matrix:\n  platform:\n    - { name: linux, runs-on: ubuntu-latest }\n    - { name: windows, runs-on: windows-latest }\n    - { name: mac, runs-on: macos-15 }",
        );
        assert_eq!(
            oses(Some("${{ matrix.platform.runs-on }}"), "", matrix),
            [Some(Linux), Some(Windows), Some(MacOs)]
        );
        // A key an entry lacks, or one that holds a map, stays unresolved for that entry.
        let partial = Some(
            "matrix:\n  include:\n    - { platform: { runs-on: windows-latest } }\n    - { platform: { os: x } }\n    - { platform: { runs-on: { group: big } } }",
        );
        assert_eq!(
            oses(Some("${{ matrix.platform.runs-on }}"), "", partial),
            [Some(Windows), None, None]
        );
        // A compound expression stays unresolvable.
        assert_eq!(
            oses(
                Some("${{ matrix.platform.runs-on || 'ubuntu-latest' }}"),
                "",
                matrix
            ),
            [None, None, None]
        );
    }

    #[test]
    fn an_expression_cigen_cant_resolve_is_unknown() {
        assert_eq!(oses(Some("${{ inputs.runner }}"), "", None), [None]);
        assert_eq!(oses(None, "${{ matrix.os }}", None), [None]);
        let from_json = Some("matrix: ${{ fromJSON(needs.setup.outputs.matrix) }}");
        assert_eq!(oses(None, "${{ matrix.os }}", from_json), [None]);
        // A matrix that doesn't set the runner leaves it as written.
        let other = Some("matrix:\n  rust: [stable, beta]");
        assert_eq!(
            oses(None, "windows-latest", other),
            [Some(Windows), Some(Windows)]
        );
    }

    #[test]
    fn a_container_job_runs_every_matrix_entry_on_linux() {
        let three = Some("matrix:\n  rust: [stable, beta, nightly]");
        assert_eq!(oses(None, "rust:latest", three), [Some(Linux); 3]);
        assert_eq!(oses(None, "", three), [Some(Linux); 3]);
        let container = runner_oses(
            Some(&"windows-latest".into()),
            "",
            true,
            Some(&serde_yaml::from_str("matrix:\n  rust: [stable, beta]").unwrap()),
        );
        assert_eq!(container, [Some(Linux); 2]);
        assert!(oses(None, "rust:latest", Some("matrix: {}")).is_empty());
    }
}
