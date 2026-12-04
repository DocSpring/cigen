//! Which jobs take cigen from the workflow's `cigen_install` job: only those whose every run is
//! on the install job's OS, since a runner on another OS can't run its build.
use crate::context::{Context, Install};
use crate::runner::runner_oses;
use anyhow::bail;
use cigen::plugin::protocol::JobDefinition;
use cigen::schema::RunnerOs;

/// The workflow's `cigen_install` job, which builds the cigen its other jobs use, if it has one.
pub(crate) fn install_job<'a>(
    jobs: &'a [JobDefinition],
    context: &Context,
) -> anyhow::Result<Option<&'a str>> {
    // `cigen_install` names the job's config id (`tools/build`); the workflow uses the name it's
    // generated as (`build`).
    Ok(match &context.install {
        Install::Job(id) if let Some(builder) = jobs.iter().find(|job| &job.config_id == id) => {
            // A job that checks its inputs runs cigen in its hash step.
            if let Some(job) = jobs
                .iter()
                .find(|job| job.skip_flow && job.id != builder.id && !can_run_build(job, builder))
            {
                bail!("{}", cant_run_build(job, builder, id));
            }
            Some(builder.id.as_str())
        }
        Install::Job(id) => {
            if let Some(job) = jobs.iter().find(|job| !job.source_files.is_empty()) {
                bail!(
                    "job '{}' needs cigen to check its inputs, but the `cigen_install` job '{id}' is in another workflow. Jobs take cigen from the install job in their own workflow.",
                    job.id
                );
            }
            None
        }
        Install::Release { .. } => None,
    })
}

/// The one OS every run of `job` is on, if there is one and cigen can tell.
fn one_os(job: &JobDefinition) -> Option<RunnerOs> {
    let oses = runner_oses(job);
    let first = *oses.first()?;
    oses.iter().all(|os| *os == first).then_some(first)?
}

/// Whether every run of `job` can run the cigen `builder` builds: each is on the builder's OS.
/// When cigen can't tell the builder's OS (an expression for its runner), every job counts.
fn can_run_build(job: &JobDefinition, builder: &JobDefinition) -> bool {
    let Some(built) = one_os(builder) else {
        return true;
    };
    runner_oses(job).iter().all(|os| *os == Some(built))
}

/// The error for a job that checks its inputs but can't run the install job's build. It names
/// the job as the config does (`test`, not a matrix instance's `test-windows`).
fn cant_run_build(job: &JobDefinition, builder: &JobDefinition, id: &str) -> String {
    let name = if job.config_id.is_empty() {
        &job.id
    } else {
        &job.config_id
    };
    let built = one_os(builder).map_or("its OS", RunnerOs::name);
    let fix =
        "or remove `cigen_install` so that every job installs the cigen release for its own runner";
    match runner_oses(job)
        .into_iter()
        .find(|os| *os != one_os(builder))
    {
        Some(Some(os)) => format!(
            "job '{name}' runs on {} and checks its inputs, but the `cigen_install` job '{id}' builds cigen on {built}, which a {} runner can't run. Either remove its `inputs` (it then runs on every commit), {fix}.",
            os.name(),
            os.name()
        ),
        _ => format!(
            "job '{name}' checks its inputs, but its runner is an expression cigen can't resolve, so it can't tell whether the job can run the cigen the `cigen_install` job '{id}' builds on {built}. Give it a runner label (or a matrix that lists its runners), remove its `inputs` (it then runs on every commit), {fix}."
        ),
    }
}

/// The install job `job` takes cigen from and waits for: the workflow's install job, unless
/// `job` is that job, or a run of it is on another OS (`can_run_build`), since it couldn't run
/// that build. Such a job gets no cigen; one that checks its inputs is an error (`install_job`).
pub(crate) fn cigen_from<'a>(
    job: &JobDefinition,
    jobs: &[JobDefinition],
    install_job: Option<&'a str>,
) -> Option<&'a str> {
    let install = install_job?;
    let builder = jobs.iter().find(|builder| builder.id == install)?;
    (job.id != install && can_run_build(job, builder)).then_some(install)
}
