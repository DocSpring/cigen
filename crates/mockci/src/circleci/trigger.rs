//! The pipeline values that say what started a pipeline, `pipeline.trigger.type`,
//! `pipeline.event.name` and `pipeline.schedule.name`, and CircleCI's refusal of a config that
//! names a pipeline value its pipeline doesn't define.
//!
//! Which values a pipeline defines, and what they hold, depends on the project's integration
//! (CircleCI's pipeline values reference, read 4 December 2026). cigen relies only on `schedule`.
//! Refusing an undefined value is mockci's model of CircleCI's compile step, not yet checked
//! against CircleCI, whose docs also describe undefined values as empty.

use super::params::Values;
use crate::event::Event;
use crate::sim::Simulator;
use anyhow::{Result, bail};
use std::collections::BTreeSet;

/// The name a scheduled pipeline's `pipeline.schedule.name` holds, unless
/// `Simulator::circleci_schedule_name` names another.
pub const SCHEDULE_NAME: &str = "mockci schedule";

/// How a CircleCI project connects to its repository, which decides the pipeline values it has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CircleciIntegration {
    /// CircleCI Cloud through the GitHub App: `pipeline.trigger.type` and `pipeline.event.name`,
    /// no `pipeline.schedule.name`.
    #[default]
    GithubApp,
    /// CircleCI Cloud through GitHub OAuth: all three.
    GithubOauth,
    /// CircleCI Server: `pipeline.schedule.name` only.
    Server,
    /// CircleCI Cloud through GitLab: none of the three (CircleCI's docs list neither
    /// `pipeline.trigger.type` nor `pipeline.schedule.name` for GitLab).
    Gitlab,
}

impl Simulator {
    /// Runs CircleCI pipelines as a project with this integration (the GitHub App by default).
    pub fn circleci_integration(&mut self, integration: CircleciIntegration) -> &mut Self {
        self.circleci_integration = integration;
        self
    }

    /// Holds the CircleCI approval job `name` in every later pipeline: it's never approved, and no
    /// job behind it runs, whatever statuses its `requires` name. Every other approval is
    /// approved.
    pub fn hold_approval(&mut self, name: &str) -> &mut Self {
        self.circleci_held.insert(name.to_string());
        self
    }

    /// A CircleCI context named `name`, with `vars`: a job whose workflow entry names it gets
    /// them, under its own `environment`. An entry naming a context mockci doesn't have is an
    /// error. Access rules (security groups, restricted projects) aren't modelled.
    pub fn circleci_context(&mut self, name: &str, vars: &[(&str, &str)]) -> &mut Self {
        self.circleci_contexts.insert(
            name.to_string(),
            (vars.iter())
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect(),
        );
        self
    }

    /// The name of the schedule that starts scheduled pipelines, which CircleCI pastes raw
    /// wherever a config says `<< pipeline.schedule.name >>` (`SCHEDULE_NAME` by default).
    pub fn circleci_schedule_name(&mut self, name: &str) -> &mut Self {
        self.circleci_schedule_name = name.to_string();
        self
    }

    /// What decides the trigger values: the integration and the schedule's name.
    pub(crate) fn circleci_trigger(&self) -> (CircleciIntegration, &str) {
        (self.circleci_integration, &self.circleci_schedule_name)
    }
}

/// Whether CircleCI can start a pipeline for `event`: anything but a GitHub-only trigger.
pub fn check_event(event: &Event) -> Result<()> {
    match event {
        Event::OnBranch { name, .. } if name != "schedule" => bail!(
            "`{name}` is a GitHub trigger; CircleCI pipelines start from a push, a pull request or a schedule"
        ),
        Event::Dispatch { .. } => bail!(
            "`workflow_dispatch` is a GitHub trigger; CircleCI pipelines start from a push, a pull request or a schedule"
        ),
        Event::PullRequestTarget { .. } => bail!(
            "`{}` is a GitHub trigger; CircleCI pipelines start from a push, a pull request or a schedule",
            event.name()
        ),
        _ => Ok(()),
    }
}

/// The trigger values `integration` defines for a pipeline started by `event`.
pub fn values(integration: CircleciIntegration, schedule_name: &str, event: &Event) -> Values {
    let scheduled = matches!(event, Event::OnBranch { name, .. } if name == "schedule");
    let (trigger, event_name, schedule) = if scheduled {
        ("schedule", "schedule", schedule_name)
    } else {
        let trigger = match integration {
            CircleciIntegration::GithubOauth => "github_oauth",
            _ => "github_app",
        };
        // The GitHub App starts a pipeline for a pull request itself; OAuth builds the push.
        let event_name = match (integration, event) {
            (CircleciIntegration::GithubApp, Event::PullRequest { .. }) => "pull_request",
            _ => "push",
        };
        (trigger, event_name, "")
    };
    let mut values = Values::new();
    if integration == CircleciIntegration::Gitlab {
        return values;
    }
    if integration != CircleciIntegration::Server {
        values.insert("pipeline.trigger.type".into(), trigger.into());
        values.insert("pipeline.event.name".into(), event_name.into());
    }
    if integration != CircleciIntegration::GithubApp {
        values.insert("pipeline.schedule.name".into(), schedule.into());
    }
    values
}

/// Refuses `text` if it names a `<< pipeline.* >>` value `values` lacks, anywhere, as
/// CircleCI's compile step does ("Unknown variable(s): …") before any job runs. An escaped
/// `\<<` names nothing.
pub fn check_known(text: &str, values: &Values) -> Result<()> {
    let mut unknown = BTreeSet::new();
    let mut rest = text;
    while let Some(start) = rest.find("<<") {
        let escaped = rest[..start].ends_with('\\');
        let after = &rest[start + 2..];
        rest = after;
        let Some(end) = after.find(">>") else { break };
        let name = after[..end].trim();
        let is_name = name.starts_with("pipeline.")
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
        if !escaped && is_name && !values.contains_key(name) {
            unknown.insert(name.to_string());
        }
    }
    if !unknown.is_empty() {
        bail!(
            "Unknown variable(s): {}",
            unknown.into_iter().collect::<Vec<_>>().join(", ")
        );
    }
    Ok(())
}
