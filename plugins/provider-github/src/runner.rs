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
/// The `runs-on` and `container:` of a job with `image`. `default` is the runner it takes from its
/// workflow's `runs_on`, which the core sends only for a job that names no runner of its own: its
/// `image` is then a container image, or the `ubuntu-latest` a job without one gets. A job with
/// no default and no image, or a container image, runs on `ubuntu-latest`.
pub(crate) fn determine_runner(image: &str, default: &[String]) -> (Option<Value>, Option<Value>) {
    let host = match default {
        [] => Value::String("ubuntu-latest".into()),
        [one] => Value::String(one.clone()),
        many => Value::Sequence(many.iter().cloned().map(Value::String).collect()),
    };
    if image.trim().is_empty() || (!default.is_empty() && !cigen::schema::is_container_image(image))
    {
        return (Some(host), None);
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
    (Some(host), Some(Value::Mapping(container)))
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
        let (runs_on, container) = determine_runner("ubuntu-24.04", &[]);
        assert_eq!(runs_on, Some(Value::String("ubuntu-24.04".into())));
        assert_eq!(container, None);

        // A Depot label is a runner label, kept as written.
        let (runs_on, container) = determine_runner("depot-windows-2025-8", &[]);
        assert_eq!(runs_on, Some(Value::String("depot-windows-2025-8".into())));
        assert_eq!(container, None);

        let (runs_on, container) = determine_runner("ubuntu:24.04", &[]);
        assert_eq!(runs_on, Some(Value::String("ubuntu-latest".into())));
        let container = container.expect("an image runs in a container");
        assert_eq!(
            container.get("image"),
            Some(&Value::String("ubuntu:24.04".into()))
        );
    }

    #[test]
    fn the_workflow_default_replaces_only_ubuntu_latest() {
        let arm = ["ubuntu-24.04-arm".to_string()];
        for image in ["", "ubuntu-latest"] {
            let (runs_on, container) = determine_runner(image, &arm);
            assert_eq!(runs_on, Some(Value::from("ubuntu-24.04-arm")), "{image}");
            assert_eq!(container, None);
        }

        let (runs_on, container) = determine_runner("rust:latest", &arm);
        assert_eq!(runs_on, Some(Value::from("ubuntu-24.04-arm")));
        assert_eq!(
            container
                .expect("the image stays the job's container")
                .get("image"),
            Some(&Value::from("rust:latest"))
        );

        let labels = ["self-hosted".to_string(), "linux".to_string()];
        let (runs_on, _) = determine_runner("", &labels);
        assert_eq!(
            runs_on,
            Some(serde_yaml::from_str("[self-hosted, linux]").unwrap())
        );
    }
}
