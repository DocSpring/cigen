//! The variables every GitHub runner sets in a job's process environment.

use crate::job::JobContext;
use crate::oidc::OidcClaims;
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
    if let (true, Some(provider)) = (job.id_token, &ctx.sim.oidc) {
        let grant = provider.grant(&claims(ctx));
        env.insert("ACTIONS_ID_TOKEN_REQUEST_URL".into(), grant.request_url);
        env.insert("ACTIONS_ID_TOKEN_REQUEST_TOKEN".into(), grant.request_token);
    }
    env
}

/// The OIDC claims of the job's run.
fn claims(ctx: &JobContext) -> OidcClaims {
    let repository = "mockci/repo".to_string();
    let git_ref = ctx.event.git_ref();
    OidcClaims {
        job_workflow_ref: format!("{repository}/{}@{git_ref}", ctx.workflow_path),
        repository,
        repository_id: ctx.sim.repository_ids.0,
        repository_owner_id: ctx.sim.repository_ids.1,
        git_ref,
        event_name: ctx.event.name().to_string(),
        sha: ctx.event.sha().to_string(),
        run_id: ctx.run_id,
        run_attempt: ctx.attempt,
    }
}
