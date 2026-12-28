//! Which jobs take cigen from the workflow's `cigen_install` job: only those whose every run is
//! on the install job's OS and architecture, since another runner can't run its build.
use crate::plugin::protocol::JobDefinition;
use crate::schema::{self, Platform, build_platform};
use anyhow::{Result, bail};
use serde_yaml::Value;

/// The workflow's `cigen_install` job (by the name it's generated as), which builds the cigen
/// its other jobs use, if it has one. `install` is the config id `cigen_install` names, or
/// None when jobs install a release. A job that checks its inputs but can't run that build
/// (`can_run_build`) is an error, since its hash step runs it.
pub fn install_job<'a>(
    jobs: &'a [JobDefinition],
    install: Option<&str>,
) -> Result<Option<&'a str>> {
    // `cigen_install` names the job's config id (`tools/build`); the workflow uses the name it's
    // generated as (`build`).
    let Some(id) = install else {
        return Ok(None);
    };
    if let Some(builder) = jobs.iter().find(|job| job.config_id == id) {
        if let Some(job) = jobs
            .iter()
            .find(|job| job.skip_flow && job.id != builder.id && !can_run_build(job, builder))
        {
            bail!("{}", cant_run_build(job, builder, id));
        }
        return Ok(Some(builder.id.as_str()));
    }
    if let Some(job) = jobs.iter().find(|job| !job.source_files.is_empty()) {
        bail!(
            "job '{}' needs cigen to check its inputs, but the `cigen_install` job '{id}' is in another workflow. Jobs take cigen from the install job in their own workflow.",
            job.id
        );
    }
    Ok(None)
}

/// The platform of each run of `job` (`cigen::schema::runner_platforms`): one, or one per entry
/// of its GitHub matrix, from its `runs-on`, else its workflow's `runs_on` (where a container
/// `image` stays its container), else its `image`. Where an expression hides it, the job's
/// `runner_platform`, else `None`.
pub fn runner_platforms(job: &JobDefinition) -> Vec<Option<Platform>> {
    let key = |key: &str| {
        job.extra.get(key).map(|value| {
            serde_yaml::from_str(value).unwrap_or_else(|_| Value::String(value.clone()))
        })
    };
    let runs = schema::runner_platforms(
        runs_on(job).as_ref(),
        &job.image,
        runs_in_container(job),
        key("strategy").as_ref(),
    );
    // A platform `github.runner_labels` gives is every run's (`schema::mapped_platform`).
    if let Some(mapped) = schema::parse_stated(&job.label_platform) {
        return runs.iter().map(|_| Some(mapped)).collect();
    }
    schema::with_stated(runs, schema::parse_stated(&job.runner_platform))
}

/// Whether every run of `job` lands on one architecture: its `runner_platform` names one, so
/// does the platform `github.runner_labels` gives its label, or
/// every run's labels fix one (`schema::runner_arch_fixed`).
pub fn runner_arch_fixed(job: &JobDefinition) -> bool {
    let fixes = |text: &str| schema::parse_stated(text).is_some_and(|stated| stated.arch.is_some());
    if fixes(&job.runner_platform) || fixes(&job.label_platform) {
        return true;
    }
    let strategy = job
        .extra
        .get("strategy")
        .map(|value| serde_yaml::from_str(value).unwrap_or_else(|_| Value::String(value.clone())));
    schema::runner_arch_fixed(
        runs_on(job).as_ref(),
        &job.image,
        runs_in_container(job),
        strategy.as_ref(),
    )
    .into_iter()
    .all(|fixed| fixed)
}

/// Whether every run of `job` is on a GitHub-hosted Windows runner (`schema::hosted_windows`).
pub fn on_hosted_windows(job: &JobDefinition) -> bool {
    let strategy = job
        .extra
        .get("strategy")
        .map(|value| serde_yaml::from_str(value).unwrap_or_else(|_| Value::String(value.clone())));
    schema::hosted_windows(
        runs_on(job).as_ref(),
        &job.image,
        runs_in_container(job),
        strategy.as_ref(),
    )
}

/// Whether every run of `job` is on a GitHub-hosted Linux runner (`schema::hosted_linux`). A job
/// with no `runs-on` and no image runs on `ubuntu-latest`.
pub fn on_hosted_linux(job: &JobDefinition) -> bool {
    let strategy = job
        .extra
        .get("strategy")
        .map(|value| serde_yaml::from_str(value).unwrap_or_else(|_| Value::String(value.clone())));
    let runs_on = runs_on(job);
    let image = if runs_on.is_none() && job.image.trim().is_empty() {
        "ubuntu-latest"
    } else {
        &job.image
    };
    schema::hosted_linux(
        runs_on.as_ref(),
        image,
        runs_in_container(job),
        strategy.as_ref(),
    )
}

/// Whether every run of `job` is on a GitHub-hosted macOS runner (`schema::hosted_macos`).
pub fn on_hosted_macos(job: &JobDefinition) -> bool {
    let strategy = job
        .extra
        .get("strategy")
        .map(|value| serde_yaml::from_str(value).unwrap_or_else(|_| Value::String(value.clone())));
    schema::hosted_macos(
        runs_on(job).as_ref(),
        &job.image,
        runs_in_container(job),
        strategy.as_ref(),
    )
}

/// Whether `job` runs in a container on its runner: its own `github: { container }`, or a
/// container `image` under its workflow's `runs_on`.
pub fn runs_in_container(job: &JobDefinition) -> bool {
    let default = !job.extra.contains_key("runs-on") && !job.default_runs_on.is_empty();
    job.extra.contains_key("container") || (default && schema::is_container_image(&job.image))
}

/// For a job that states `runner_platform`, the expression its hash steps pass as
/// `--runs-on` (`cigen::schema::runs_on_value`), or why its runner can't be evaluated in the
/// planner. `None` for a job that states no platform.
pub fn runs_on_value(job: &JobDefinition) -> Option<Result<String, String>> {
    if job.runner_platform.is_empty() {
        return None;
    }
    let runs_on = runs_on(job);
    Some(schema::runs_on_value(runs_on.as_ref(), &job.image))
}

/// For a job whose runner is an expression (STATUS known problem 46): what another job's hash
/// step can pass for it (`schema::runs_on_value`, `Err` when it reads `needs`, `matrix` or
/// `strategy`), and what its own hash step can pass (`schema::runs_on_value_in_job`). `None`
/// for a runner with no expression.
pub fn expression_runner_values(
    job: &JobDefinition,
) -> Option<(Result<String, String>, Result<String, String>)> {
    let runs_on = runs_on(job);
    let mut texts = String::new();
    match &runs_on {
        Some(value) => texts.push_str(&serde_yaml::to_string(value).unwrap_or_default()),
        None => texts.push_str(&job.image),
    }
    if !texts.contains("${{") {
        return None;
    }
    Some((
        schema::runs_on_value(runs_on.as_ref(), &job.image),
        schema::runs_on_value_in_job(runs_on.as_ref(), &job.image),
    ))
}

/// Whether `job` reads `vars` in its runner (stated or not).
pub fn runner_reads_vars(job: &JobDefinition) -> bool {
    let runs_on = runs_on(job);
    schema::runner_reads_vars(runs_on.as_ref(), &job.image)
}

/// Whether `job` states `runner_platform` and its runner reads `vars`, which a job with a GitHub
/// `environment` sees differently from the planner.
pub fn stated_runner_reads_vars(job: &JobDefinition) -> bool {
    if job.runner_platform.is_empty() {
        return false;
    }
    let runs_on = runs_on(job);
    schema::runner_reads_vars(runs_on.as_ref(), &job.image)
}

/// The job's `runs-on`: its own, else the one it takes from its workflow's `runs_on`.
fn runs_on(job: &JobDefinition) -> Option<Value> {
    job.extra
        .get("runs-on")
        .map(|value| serde_yaml::from_str(value).unwrap_or_else(|_| Value::String(value.clone())))
        .or_else(|| default_runs_on(job))
}

/// The `runs-on` `job` takes from its workflow's `runs_on`, as GitHub takes it.
fn default_runs_on(job: &JobDefinition) -> Option<Value> {
    match job.default_runs_on.as_slice() {
        [] => None,
        [one] => Some(Value::String(one.clone())),
        many => Some(Value::Sequence(
            many.iter().cloned().map(Value::String).collect(),
        )),
    }
}

/// The one platform every run of `builder` builds on, if cigen can tell.
fn built_on(builder: &JobDefinition) -> Option<Platform> {
    build_platform(&runner_platforms(builder))
}

/// Whether every run of `job` can run the cigen `builder` builds (`cigen::schema::can_run_build`):
/// on the builder's OS and architecture, or on Linux when cigen can't tell the builder's.
fn can_run_build(job: &JobDefinition, builder: &JobDefinition) -> bool {
    let built = built_on(builder);
    runner_platforms(job)
        .iter()
        .all(|run| schema::can_run_build(*run, built))
}

/// The error for a job that checks its inputs but can't run the install job's build. It names
/// the job as the config does (`test`, not a matrix instance's `test-windows`).
fn cant_run_build(job: &JobDefinition, builder: &JobDefinition, id: &str) -> String {
    let name = if job.config_id.is_empty() {
        &job.id
    } else {
        &job.config_id
    };
    let built = built_on(builder);
    let fix =
        "or remove `cigen_install` so that every job installs the cigen release for its own runner";
    let run = runner_platforms(job)
        .into_iter()
        .find(|run| !schema::can_run_build(*run, built));
    match (run.flatten(), built) {
        (None, _) => format!(
            "job '{name}' checks its inputs, but its runner is an expression or a runner group cigen can't resolve, so it can't tell whether the job can run the cigen the `cigen_install` job '{id}' builds on {}. Give it a runner label (or a matrix that lists its runners), state its platform with `runner_platform`, remove its `inputs` (it then runs on every commit), {fix}.",
            built.map_or("its runner".to_string(), Platform::name)
        ),
        (Some(run), None) => format!(
            "job '{name}' runs on {} and checks its inputs, but cigen can't tell which platform the `cigen_install` job '{id}' builds cigen on (its runner is an expression, or a matrix over several platforms), so only a Linux job may take that build. Give the install job one runner label, remove this job's `inputs` (it then runs on every commit), {fix}.",
            run.os.name()
        ),
        (Some(run), Some(built)) => {
            // The architecture only when it's what differs.
            let (run, built) = if run.os == built.os {
                (run.name(), built.name())
            } else {
                (run.os.name().to_string(), built.os.name().to_string())
            };
            format!(
                "job '{name}' runs on {run} and checks its inputs, but the `cigen_install` job '{id}' builds cigen on {built}, which a {run} runner can't run. Either remove its `inputs` (it then runs on every commit), {fix}."
            )
        }
    }
}

/// The install job `job` takes cigen from and waits for: the workflow's install job, unless
/// `job` is that job, or a run of it is on another platform (`can_run_build`), since it couldn't run
/// that build. Such a job gets no cigen; one that checks its inputs is an error (`install_job`).
/// A job that calls a reusable workflow (`uses:`) runs no steps, so it takes none either: its
/// generated `needs` is its own, and the planner's conditions must read only those.
pub fn cigen_from<'a>(
    job: &JobDefinition,
    jobs: &[JobDefinition],
    install_job: Option<&'a str>,
) -> Option<&'a str> {
    if job.extra.contains_key("uses") {
        return None;
    }
    let install = install_job?;
    let builder = jobs.iter().find(|builder| builder.id == install)?;
    (job.id != install && can_run_build(job, builder)).then_some(install)
}
