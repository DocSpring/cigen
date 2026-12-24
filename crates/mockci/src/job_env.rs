//! The variables every GitHub runner sets in a job's process environment.

use crate::job::JobContext;
use crate::oidc::{OidcClaims, OidcGrant, OidcProvider};
use crate::workflow::Job;
use std::collections::BTreeMap;

/// Revokes the job's OIDC grant when dropped, so a token request outlives its job no more
/// than it does on GitHub, however the job ends.
pub(crate) struct GrantGuard<'a>(Option<(&'a dyn OidcProvider, OidcGrant)>);

impl<'a> GrantGuard<'a> {
    pub(crate) fn new(provider: &'a dyn OidcProvider, grant: OidcGrant) -> Self {
        Self(Some((provider, grant)))
    }

    pub(crate) fn none() -> Self {
        Self(None)
    }
}

impl Drop for GrantGuard<'_> {
    fn drop(&mut self) {
        if let Some((provider, grant)) = self.0.take() {
            provider.revoke(&grant);
        }
    }
}

/// Where the job finds the event's payload: under `RUNNER_TEMP`, as on GitHub.
pub(crate) fn event_path(ctx: &JobContext) -> std::path::PathBuf {
    ctx.temp.join("_github_workflow").join("event.json")
}

/// `<repository>/<workflow file>@<ref>`, as GitHub sets it for the workflow a run started.
pub(crate) fn workflow_ref(ctx: &JobContext) -> String {
    format!("mockci/repo/{}@{}", ctx.workflow_path, ctx.event.git_ref())
}

/// The runner's own environment, with GitHub's variables set over it, and the guard of the
/// job's OIDC grant, if it has one.
pub(crate) fn defaults<'a>(
    ctx: &JobContext<'a>,
    job: &Job,
) -> (BTreeMap<String, String>, GrantGuard<'a>) {
    let workspace = ctx.workspace.to_string_lossy().into_owned();
    let mut env = ctx.sim.runner_env.clone();
    env.extend([
        ("CI".into(), "true".into()),
        ("GITHUB_ACTIONS".into(), "true".into()),
        ("GITHUB_EVENT_NAME".into(), ctx.event.name().into()),
        (
            "GITHUB_EVENT_PATH".into(),
            event_path(ctx).to_string_lossy().into_owned(),
        ),
        ("GITHUB_JOB".into(), job.id.clone()),
        // mockci's own API: nothing a job runs ever reaches GitHub's.
        ("GITHUB_API_URL".into(), ctx.sim.api.url.clone()),
        ("GITHUB_REF".into(), ctx.event.git_ref()),
        ("GITHUB_REPOSITORY".into(), "mockci/repo".into()),
        ("GITHUB_REPOSITORY_OWNER".into(), "mockci".into()),
        // `<repository>/<workflow file>@<ref>`, as GitHub sets it for the workflow a run started.
        ("GITHUB_WORKFLOW_REF".into(), workflow_ref(ctx)),
        (
            "GITHUB_REPOSITORY_ID".into(),
            ctx.sim.repository_ids.0.to_string(),
        ),
        ("GITHUB_RUN_ID".into(), ctx.run_id.to_string()),
        ("GITHUB_RUN_ATTEMPT".into(), ctx.attempt.to_string()),
        ("GITHUB_SHA".into(), ctx.event.sha().into()),
        ("GITHUB_WORKSPACE".into(), workspace),
        ("HOME".into(), ctx.home.to_string_lossy().into_owned()),
        ("RUNNER_OS".into(), job.runner_os().into()),
        (
            "RUNNER_ARCH".into(),
            job.runner_arch_in(ctx.sim.pool_arch).into(),
        ),
        (
            "RUNNER_TEMP".into(),
            ctx.temp.to_string_lossy().into_owned(),
        ),
    ]);
    let mut guard = GrantGuard(None);
    let fork = ctx.sim.is_fork_run(ctx.event);
    if let (true, false, Some(provider)) = (job.id_token, fork, &ctx.sim.oidc) {
        let grant = provider.grant(&claims(ctx));
        env.insert(
            "ACTIONS_ID_TOKEN_REQUEST_URL".into(),
            grant.request_url.clone(),
        );
        env.insert(
            "ACTIONS_ID_TOKEN_REQUEST_TOKEN".into(),
            grant.request_token.clone(),
        );
        guard.0 = Some((provider.as_ref(), grant));
    }
    (env, guard)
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
