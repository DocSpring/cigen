//! Where a job runs (a runner label or a container image), and whether it needs Node for the
//! JavaScript actions cigen adds.
use crate::steps::is_node_action;
use crate::yaml::parse_yaml_value;
use cigen::plugin::protocol::JobDefinition;
use serde_yaml::{Mapping, Value};

/// Whether `job` runs on a Windows runner: its `runs-on` (from its `github:` keys, as a label,
/// a list of labels or a `labels:` group) or else its `image` names one (`windows-latest`,
/// `windows-11-arm`, a self-hosted `windows` label). A container job runs on Linux, and an
/// expression (`${{ matrix.os }}`) can't be told, so neither counts.
pub(crate) fn runs_on_windows(job: &JobDefinition) -> bool {
    fn names_windows(value: &Value) -> bool {
        match value {
            Value::String(label) => label.trim().to_ascii_lowercase().starts_with("windows"),
            Value::Sequence(labels) => labels.iter().any(names_windows),
            Value::Mapping(group) => group.get("labels").is_some_and(names_windows),
            _ => false,
        }
    }
    if job.extra.contains_key("container") {
        return false;
    }
    match job.extra.get("runs-on") {
        Some(runs_on) => names_windows(&parse_yaml_value(runs_on)),
        None => {
            !cigen::schema::is_container_image(&job.image)
                && names_windows(&Value::String(job.image.clone()))
        }
    }
}

/// Check if job needs Node runtime (for GitHub Actions that require it)
pub(crate) fn job_needs_node_runtime(
    user_steps: &[Mapping],
    has_skip_flow: bool,
    has_download_step: bool,
) -> bool {
    // Skip flow uses actions/cache which needs Node
    if has_skip_flow {
        return true;
    }

    // Download artifact step needs Node
    if has_download_step {
        return true;
    }

    // Check user steps for Node-requiring actions
    user_steps.iter().any(|step| {
        step.get("uses")
            .and_then(Value::as_str)
            .is_some_and(is_node_action)
    })
}
pub(crate) fn determine_runner(image: &str) -> (Option<Value>, Option<Value>) {
    if image.trim().is_empty() {
        return (Some(Value::String("ubuntu-latest".into())), None);
    }

    // A runner label (`ubuntu-latest`, `macos-15`) or an expression (`${{ matrix.os }}`) is
    // `runs-on`; an image such as `ubuntu:24.04` runs in a container on the default runner.
    if !cigen::schema::is_container_image(image) {
        return (Some(Value::String(image.to_string())), None);
    }

    let mut container = Mapping::new();
    container.insert(
        Value::String("image".into()),
        Value::String(image.to_string()),
    );
    (
        Some(Value::String("ubuntu-latest".into())),
        Some(Value::Mapping(container)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_runners_by_image_and_runs_on() {
        let job = |image: &str, extra: &[(&str, &str)]| JobDefinition {
            image: image.into(),
            extra: extra
                .iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect(),
            ..Default::default()
        };
        for windows in [
            job("windows-latest", &[]),
            job("windows-11-arm", &[]),
            job("rust:latest", &[("runs-on", "windows-2022")]),
            job("", &[("runs-on", "[self-hosted, Windows, X64]")]),
            job("", &[("runs-on", "{group: big, labels: [windows-latest]}")]),
        ] {
            assert!(runs_on_windows(&windows), "{windows:?}");
        }
        for other in [
            job("", &[]),
            job("ubuntu-latest", &[]),
            job("macos-15", &[]),
            job("rust:latest", &[]),
            job("${{ matrix.os }}", &[]),
            job("windows-latest", &[("container", "rust:latest")]),
            job("windows-latest", &[("runs-on", "ubuntu-latest")]),
        ] {
            assert!(!runs_on_windows(&other), "{other:?}");
        }
    }

    #[test]
    fn runner_labels_become_runs_on_and_images_become_containers() {
        let (runs_on, container) = determine_runner("ubuntu-24.04");
        assert_eq!(runs_on, Some(Value::String("ubuntu-24.04".into())));
        assert_eq!(container, None);

        let (runs_on, container) = determine_runner("ubuntu:24.04");
        assert_eq!(runs_on, Some(Value::String("ubuntu-latest".into())));
        let container = container.expect("an image runs in a container");
        assert_eq!(
            container.get("image"),
            Some(&Value::String("ubuntu:24.04".into()))
        );
    }
}
