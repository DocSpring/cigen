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

    /// The OS as `runner_platform` writes it: `linux`, `macos` or `windows`.
    pub fn stated_name(self) -> &'static str {
        match self {
            RunnerOs::Linux => "linux",
            RunnerOs::MacOs => "macos",
            RunnerOs::Windows => "windows",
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
/// (`ubuntu-latest`, `self-hosted`) count as Linux. A group without labels is `None`: its runners
/// can be on any OS. A runner vendor's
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
    // A group holds whatever runners its owner put in it, Windows or self-hosted ones among
    // them, so a group without labels names no platform.
    let group_only = runs_on.is_some_and(|runs_on| {
        runs_on.get("group").is_some()
            && runs_on
                .get("labels")
                .map(labels)
                .unwrap_or_default()
                .is_empty()
    });
    if group_only {
        return entries.iter().map(|_| None).collect();
    }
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

/// Whether each run of a job on GitHub lands on one architecture whatever runner picks it up
/// ([`super::platform::labels_fix_arch`]), read as [`runner_platforms`] reads the runs. A job in
/// a container image with no `runs-on` runs on `ubuntu-latest`, so it does. A run whose labels
/// are still an expression, or a group without labels, doesn't: only a stated
/// `runner_platform` with an architecture can fix it.
pub fn runner_arch_fixed(
    runs_on: Option<&Value>,
    image: &str,
    container: bool,
    strategy: Option<&Value>,
) -> Vec<bool> {
    let entries = strategy
        .and_then(|strategy| strategy.get("matrix"))
        .and_then(matrix_entries)
        .unwrap_or_else(|| vec![Mapping::new()]);
    let in_group = runs_on.is_some_and(|runs_on| runs_on.get("group").is_some());
    let runner = runs_on.map_or_else(|| vec![image.to_string()], labels);
    entries
        .iter()
        .map(|entry| {
            let Some(labels) = fill_matrix(&runner, entry)
                .iter()
                .map(|label| super::vendor_labels::github_label(label))
                .collect::<Option<Vec<String>>>()
            else {
                return false;
            };
            if runs_on.is_none()
                && (container
                    || labels
                        .iter()
                        .all(|image| image.trim().is_empty() || is_container_image(image)))
            {
                return true;
            }
            !labels.is_empty()
                && !labels.iter().any(|label| label.contains("${{"))
                && super::platform::labels_fix_arch(&labels, in_group)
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
mod tests;
