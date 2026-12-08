//! What a CircleCI job and config see of the pipeline: the variables CircleCI sets in every job,
//! the branch it builds and `<< pipeline.* >>` values.

use super::config::Config;
use super::continuation::json_to_yaml;
use super::params::{self, Values};
use super::trigger::{self, CircleciIntegration};
use crate::event::Event;
use crate::sim::Simulator;
use anyhow::Result;
use std::collections::BTreeMap;

/// The branch CircleCI builds: a pull request builds its head branch's commit, so pass the
/// head commit as the event's `sha`. A merge group is a push of its `gh-readonly-queue/...`
/// branch.
pub fn branch(event: &Event) -> String {
    match event {
        Event::Push { branch, .. } => branch.clone(),
        Event::PullRequest { head, .. } => head.clone(),
        Event::MergeGroup { .. } => event.ref_name(),
        // A schedule (`OnBranch`); `run_circleci` refuses the rest.
        Event::OnBranch { branch, .. }
        | Event::Dispatch { branch, .. }
        | Event::PullRequestTarget { branch, .. } => branch.clone(),
        Event::TagPush { .. } => String::new(),
    }
}

/// The tag a tag pipeline builds; empty for any other pipeline, as `<< pipeline.git.tag >>` is.
pub fn tag(event: &Event) -> String {
    match event {
        Event::TagPush { tag, .. } => tag.clone(),
        _ => String::new(),
    }
}

impl Simulator {
    /// The repository's name, as CircleCI's variables and OIDC claims give it: the fixture's
    /// directory name, under the `mockci` organization.
    pub(super) fn circleci_repo_name(&self) -> String {
        self.repo
            .file_name()
            .map_or("repo".into(), |n| n.to_string_lossy().into_owned())
    }

    /// The variables CircleCI sets in every job, then the project's environment variables
    /// (the simulator's secrets and runner environment).
    pub(super) fn circleci_env(
        &self,
        event: &Event,
        branch: &str,
        job: &str,
        run_id: i64,
        job_row: i64,
    ) -> BTreeMap<String, String> {
        let repo_name = self.circleci_repo_name();
        let mut env = BTreeMap::from([
            ("CI".to_string(), "true".to_string()),
            ("CIRCLECI".into(), "true".into()),
            ("CIRCLE_BRANCH".into(), branch.to_string()),
            ("CIRCLE_SHA1".into(), event.sha().to_string()),
            ("CIRCLE_JOB".into(), job.to_string()),
            ("CIRCLE_BUILD_NUM".into(), job_row.to_string()),
            (
                "CIRCLE_WORKFLOW_ID".into(),
                format!("mockci-workflow-{run_id}"),
            ),
            (
                "CIRCLE_REPOSITORY_URL".into(),
                format!("file://{}", self.repo.display()),
            ),
            ("CIRCLE_PROJECT_USERNAME".into(), "mockci".into()),
            ("CIRCLE_PROJECT_REPONAME".into(), repo_name.clone()),
        ]);
        if let Event::PullRequest { number, .. } = event {
            env.insert("CIRCLE_PR_NUMBER".into(), number.to_string());
            env.insert(
                "CIRCLE_PULL_REQUEST".into(),
                format!("https://github.com/mockci/{repo_name}/pull/{number}"),
            );
        }
        if let Event::TagPush { tag, .. } = event {
            env.insert("CIRCLE_TAG".into(), tag.clone());
        }
        if self.is_fork_run(event) {
            env.insert("CIRCLE_PR_USERNAME".into(), "mockci-contributor".into());
            env.insert("CIRCLE_PR_REPONAME".into(), repo_name.clone());
        } else {
            env.extend(self.secrets.clone());
        }
        env.extend(self.runner_env.clone());
        env
    }
}

/// `<< pipeline.* >>` values for a config, from the parameters it was given.
pub fn pipeline_values(
    config: &Config,
    given: &serde_json::Map<String, serde_json::Value>,
    event: &Event,
    (integration, schedule_name): (CircleciIntegration, &str),
    id: &str,
) -> Result<(Values, BTreeMap<String, String>)> {
    let resolved = params::resolve(&config.parameters, &json_to_yaml(given)?, "the pipeline")?;
    let mut values = Values::from([
        ("pipeline.git.branch".to_string(), branch(event)),
        ("pipeline.git.tag".to_string(), tag(event)),
        ("pipeline.git.revision".to_string(), event.sha().to_string()),
        ("pipeline.id".to_string(), id.to_string()),
    ]);
    values.extend(trigger::values(integration, schedule_name, event));
    for (name, value) in &resolved {
        values.insert(format!("pipeline.parameters.{name}"), value.clone());
    }
    Ok((values, resolved))
}

/// A pipeline's `pipeline.id`: new for each pipeline, and the same in its continued config.
pub fn pipeline_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let n = COUNT.fetch_add(1, Ordering::Relaxed);
    let mixed = nanos ^ (u128::from(std::process::id()) << 64) ^ (u128::from(n) << 96);
    let hex = format!("{mixed:032x}");
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}
