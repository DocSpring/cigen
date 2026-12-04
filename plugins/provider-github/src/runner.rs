//! Where a job runs (a runner label or a container image), and whether it needs Node for the
//! JavaScript actions cigen adds.
use crate::steps::is_node_action;
use serde_yaml::{Mapping, Value};

/// Check if job needs Node runtime (for GitHub Actions that require it)
pub(crate) fn job_needs_node_runtime(
    user_steps: &[Mapping],
    has_skip_flow: bool,
    has_download_step: bool,
    package_cache_steps: &[Mapping],
) -> bool {
    // Skip flow uses actions/cache which needs Node
    if has_skip_flow {
        return true;
    }

    // Download artifact step needs Node
    if has_download_step {
        return true;
    }

    // Package cache steps use actions/cache
    if !package_cache_steps.is_empty() {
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

    if image.trim().starts_with("${{") {
        return (Some(Value::String(image.to_string())), None);
    }

    // A runner label (`ubuntu-latest`, `macos-15`) never contains `:` or `/`; an image such as
    // `ubuntu:24.04` does, and runs in a container on the default runner.
    let is_runner_label = !image.contains(':') && !image.contains('/');
    if is_runner_label
        && (image.starts_with("ubuntu")
            || image.starts_with("macos")
            || image.starts_with("windows"))
    {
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
