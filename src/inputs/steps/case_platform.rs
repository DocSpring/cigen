//! Whether every run of a job is on Linux, where file names are case-sensitive. The
//! environment-file search follows a name in another letter case (`sh tools/B.sh` reaching
//! `tools/b.sh`) because macOS and Windows runners ignore case (#570). On a Linux runner that
//! name can't reach the other file, and following it only finds words in prose (`changes` in a
//! docstring reaching a project's `CHANGES`). A job cigen can't place keeps the case matches.

use crate::schema::{CigenConfig, Job};
use serde_yaml::{Mapping, Value};

/// Whether every run of `job` is on a Linux machine whose workspace is case-sensitive, for each
/// provider the config generates for. Only the job's own keys can say so: the planner checks its
/// own workspace for case folding, never each job's. On GitHub, a GitHub-hosted Linux runner, with
/// a matrix's entries filled in (`Job::github_hosted_linux`). On CircleCI, a cloud executor for
/// Linux (`circleci_linux`).
pub(super) fn linux_only(config: &CigenConfig, job: &Job) -> bool {
    let has = |provider: &str| config.providers.iter().any(|p| p == provider);
    if !has("github") && !has("circleci") {
        return false;
    }
    let github = !has("github") || job.github_hosted_linux(config.default_runs_on(job));
    let circleci = !has("circleci") || circleci_linux(config, job);
    github && circleci
}

/// Whether a CircleCI job runs on a cloud Linux executor: a Docker image (the default, or the
/// job's `image`), or `machine` with CircleCI's own Ubuntu image, with no `macos:` key and no
/// resource class for macOS, Windows or a self-hosted runner (`namespace/name`, whose machine
/// can be anything). An executor counts only when it is one of the config's `executors:` that
/// says Linux the same way; an orb's executor can be anything.
fn circleci_linux(config: &CigenConfig, job: &Job) -> bool {
    job.circleci
        .as_ref()
        .is_none_or(|block| says_linux(config, block, true))
}

fn says_linux(config: &CigenConfig, keys: &Mapping, follow: bool) -> bool {
    let text = |key: &str| keys.get(key).and_then(Value::as_str).map(str::to_lowercase);
    let cloud_linux = |class: &str| {
        !(class.contains("<<")
            || class.contains('/')
            || class.contains("windows")
            || class.contains("macos"))
    };
    if keys.contains_key("macos")
        || text("resource_class").is_some_and(|class| !cloud_linux(&class))
    {
        return false;
    }
    let ubuntu = |image: Option<&Value>| {
        image.is_none_or(|image| (image.as_str()).is_some_and(|image| image.starts_with("ubuntu-")))
    };
    let machine = match keys.get("machine") {
        None | Some(Value::Bool(true)) => true,
        Some(Value::Mapping(machine)) => ubuntu(machine.get("image")),
        Some(image) => ubuntu(Some(image)),
    };
    if !machine {
        return false;
    }
    let executor = match keys.get("executor") {
        Some(Value::String(name)) => Some(name.as_str()),
        Some(Value::Mapping(executor)) => executor.get("name").and_then(Value::as_str),
        Some(_) => return false,
        None => None,
    };
    executor.is_none_or(|name| follow && names_linux_executor(config, name))
}

/// Whether `name` is one of the config's `executors:` whose keys say Linux.
fn names_linux_executor(config: &CigenConfig, name: &str) -> bool {
    (config.circleci.as_ref())
        .and_then(|block| block.get("executors"))
        .and_then(Value::as_mapping)
        .and_then(|executors| executors.get(name))
        .and_then(Value::as_mapping)
        .is_some_and(|executor| says_linux(config, executor, false))
}
