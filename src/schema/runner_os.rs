//! The OS a GitHub job runs on, for each of its runs: one, or one per entry of its
//! `strategy.matrix`. The GitHub provider decides with it whether a job can run the cigen an
//! install job built, and whether the planner can hash it; `cigen replay` counts Windows runs
//! with it.
use super::is_container_image;
use serde_yaml::{Mapping, Value};
use std::collections::BTreeSet;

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

/// The OS of each run of a job on GitHub, from its `runs-on` (a label, a list of labels, or a
/// group with `labels:`) or else its `image`, with `${{ matrix.<key> }}` filled in from each entry
/// of its `strategy.matrix` when the matrix lists them. A job with a `container:`, or whose image
/// is a container image, runs on Linux. Labels name the OS: `windows-*` or `windows`, `macos-*`
/// or `macos`; any other labels (`ubuntu-latest`, `self-hosted`, a group without labels) count as
/// Linux. `None` for a run whose labels still hold an expression (`${{ inputs.runner }}`, or
/// `${{ matrix.os }}` with a matrix built from an expression).
pub fn runner_oses(
    runs_on: Option<&Value>,
    image: &str,
    container: bool,
    strategy: Option<&Value>,
) -> Vec<Option<RunnerOs>> {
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
            if container || container_image {
                Some(RunnerOs::Linux)
            } else {
                labels_os(&labels)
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

/// `labels` with `${{ matrix.<key> }}` filled in from `entry`.
fn fill_matrix(labels: &[String], entry: &Mapping) -> Vec<String> {
    labels
        .iter()
        .map(|label| {
            let mut label = label.clone();
            for (key, value) in entry {
                let (Some(key), Some(value)) = (key.as_str(), value.as_str()) else {
                    continue;
                };
                for form in [
                    format!("${{{{ matrix.{key} }}}}"),
                    format!("${{{{matrix.{key}}}}}"),
                ] {
                    label = label.replace(&form, value);
                }
            }
            label
        })
        .collect()
}

/// The entries of a GitHub matrix, as GitHub builds them: the combinations of its dimensions,
/// minus `exclude`, with each `include` merged into every combination whose original values it
/// doesn't overwrite, or added as an entry of its own. `None` when any part is an expression.
pub fn matrix_entries(matrix: &Value) -> Option<Vec<Mapping>> {
    let matrix = matrix.as_mapping()?;
    let mut dims: Vec<(Value, Vec<Value>)> = Vec::new();
    for (key, values) in matrix {
        if matches!(key.as_str(), Some("include" | "exclude")) {
            continue;
        }
        dims.push((key.clone(), values.as_sequence()?.clone()));
    }
    let list = |key: &str| -> Option<Vec<Mapping>> {
        match matrix.get(key) {
            None => Some(Vec::new()),
            Some(Value::Sequence(items)) => items.iter().map(|i| i.as_mapping().cloned()).collect(),
            Some(_) => None,
        }
    };
    let (include, exclude) = (list("include")?, list("exclude")?);

    let mut combos: Vec<Mapping> = if dims.is_empty() {
        Vec::new()
    } else {
        vec![Mapping::new()]
    };
    for (key, values) in &dims {
        combos = combos
            .iter()
            .flat_map(|combo| {
                values.iter().map(move |value| {
                    let mut next = combo.clone();
                    next.insert(key.clone(), value.clone());
                    next
                })
            })
            .collect();
    }
    combos.retain(|combo| {
        !exclude
            .iter()
            .any(|ex| ex.iter().all(|(k, v)| combo.get(k) == Some(v)))
    });
    let original: BTreeSet<String> = dims
        .iter()
        .filter_map(|(key, _)| key.as_str().map(str::to_string))
        .collect();
    let base = combos.len();
    for entry in &include {
        let mut merged = false;
        for combo in combos.iter_mut().take(base) {
            let keeps_originals = entry.iter().all(|(k, v)| {
                !k.as_str().is_some_and(|k| original.contains(k)) || combo.get(k) == Some(v)
            });
            if keeps_originals {
                for (k, v) in entry {
                    combo.insert(k.clone(), v.clone());
                }
                merged = true;
            }
        }
        if !merged {
            combos.push(entry.clone());
        }
    }
    Some(combos)
}

/// The labels of a `runs-on`: a label, a list of them (`[self-hosted, windows]`), or a mapping
/// with `labels:` (and maybe `group:`).
pub fn labels(runs_on: &Value) -> Vec<String> {
    match runs_on {
        Value::String(label) => vec![label.clone()],
        Value::Sequence(items) => items
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
        Value::Mapping(map) => map.get("labels").map(labels).unwrap_or_default(),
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
        let include =
            Some("matrix:\n  include:\n    - os: windows-latest\n    - os: ubuntu-latest");
        assert_eq!(
            oses(None, "${{ matrix.os }}", include),
            [Some(Windows), Some(Linux)]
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
