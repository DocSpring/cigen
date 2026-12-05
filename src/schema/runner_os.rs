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
/// (`ubuntu-latest`, `self-hosted`, a group without labels) count as Linux. `None` for a run
/// whose labels, or whose group without labels, still hold an expression (`${{ inputs.runner }}`,
/// `${{ vars.GROUP }}`, or `${{ matrix.os }}` with a matrix built from an expression).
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
            let labels = fill_matrix(&runner, entry);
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
