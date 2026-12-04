//! The variables every GitHub runner sets in a job's process environment.

use crate::job::JobContext;
use crate::workflow::Job;
use std::collections::BTreeMap;

/// The runner's own environment, with GitHub's variables set over it.
pub(crate) fn defaults(ctx: &JobContext, job: &Job) -> BTreeMap<String, String> {
    let workspace = ctx.workspace.to_string_lossy().into_owned();
    let mut env = ctx.sim.runner_env.clone();
    env.extend([
        ("CI".into(), "true".into()),
        ("GITHUB_ACTIONS".into(), "true".into()),
        ("GITHUB_EVENT_NAME".into(), ctx.event.name().into()),
        ("GITHUB_JOB".into(), job.id.clone()),
        ("GITHUB_REF".into(), ctx.event.git_ref()),
        ("GITHUB_RUN_ID".into(), ctx.run_id.to_string()),
        ("GITHUB_RUN_ATTEMPT".into(), ctx.attempt.to_string()),
        ("GITHUB_SHA".into(), ctx.event.sha().into()),
        ("GITHUB_WORKSPACE".into(), workspace),
        ("HOME".into(), ctx.home.to_string_lossy().into_owned()),
        ("RUNNER_OS".into(), "Linux".into()),
        (
            "RUNNER_TEMP".into(),
            ctx.temp.to_string_lossy().into_owned(),
        ),
    ]);
    env
}
