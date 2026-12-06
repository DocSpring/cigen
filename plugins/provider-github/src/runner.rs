use crate::steps::is_node_action;
use serde_yaml::{Mapping, Value};

/// The OS of each run of `job`: `cigen::planning::runner_platforms` without the architecture.
#[cfg(test)]
pub(crate) fn runner_oses(
    job: &cigen::plugin::protocol::JobDefinition,
) -> Vec<Option<cigen::schema::RunnerOs>> {
    cigen::planning::runner_platforms(job)
        .into_iter()
        .map(|platform| platform.map(|platform| platform.os))
        .collect()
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
    use cigen::plugin::protocol::JobDefinition;

    #[test]
    fn a_jobs_runner_os_comes_from_runs_on_strategy_and_container() {
        let job = |image: &str, extra: &[(&str, &str)]| JobDefinition {
            image: image.into(),
            extra: extra
                .iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect(),
            ..Default::default()
        };
        use cigen::schema::RunnerOs::{Linux, Windows};
        assert_eq!(runner_oses(&job("windows-latest", &[])), [Some(Windows)]);
        assert_eq!(
            runner_oses(&job("depot-windows-2025", &[])),
            [Some(Windows)]
        );
        assert_eq!(
            runner_oses(&job("rust:latest", &[("runs-on", "windows-2022")])),
            [Some(Windows)]
        );
        assert_eq!(
            runner_oses(&job("windows-latest", &[("container", "rust:latest")])),
            [Some(Linux)]
        );
        assert_eq!(
            runner_oses(&job(
                "${{ matrix.os }}",
                &[("strategy", "matrix:\n  os: [ubuntu-latest, windows-latest]")]
            )),
            [Some(Linux), Some(Windows)]
        );
        assert_eq!(
            runner_oses(&job("", &[("runs-on", "${{ inputs.runner }}")])),
            [None]
        );
    }

    #[test]
    fn runner_labels_become_runs_on_and_images_become_containers() {
        let (runs_on, container) = determine_runner("ubuntu-24.04");
        assert_eq!(runs_on, Some(Value::String("ubuntu-24.04".into())));
        assert_eq!(container, None);

        // A Depot label is a runner label, kept as written.
        let (runs_on, container) = determine_runner("depot-windows-2025-8");
        assert_eq!(runs_on, Some(Value::String("depot-windows-2025-8".into())));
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
