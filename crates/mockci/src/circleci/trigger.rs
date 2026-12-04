//! The pipeline values that say what started a pipeline, `pipeline.trigger.type`,
//! `pipeline.event.name` and `pipeline.schedule.name`, and CircleCI's refusal of a config that
//! names a pipeline value its pipeline doesn't define.
//!
//! Which values a pipeline defines depends on the project's integration (CircleCI's pipeline
//! values reference, read 4 December 2026). What a push's `pipeline.trigger.type` holds on an
//! OAuth project is mockci's stand-in; only `schedule` is relied on.

use super::params::Values;
use crate::event::Event;
use crate::sim::Simulator;
use anyhow::{Result, bail};
use std::collections::BTreeSet;

/// The name a scheduled pipeline's `pipeline.schedule.name` holds.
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
}

impl Simulator {
    /// Runs CircleCI pipelines as a project with this integration (the GitHub App by default).
    pub fn circleci_integration(&mut self, integration: CircleciIntegration) -> &mut Self {
        self.circleci_integration = integration;
        self
    }
}

/// Whether CircleCI can start a pipeline for `event`: anything but a GitHub-only trigger.
pub fn check_event(event: &Event) -> Result<()> {
    match event {
        Event::OnBranch { name, .. } if name != "schedule" => bail!(
            "`{name}` is a GitHub trigger; CircleCI pipelines start from a push, a pull request or a schedule"
        ),
        _ => Ok(()),
    }
}

/// The trigger values `integration` defines for a pipeline started by `event`.
pub fn values(integration: CircleciIntegration, event: &Event) -> Values {
    let scheduled = matches!(event, Event::OnBranch { name, .. } if name == "schedule");
    let (trigger, event_name, schedule) = if scheduled {
        ("schedule", "schedule", SCHEDULE_NAME)
    } else {
        let trigger = match integration {
            CircleciIntegration::GithubOauth => "github_oauth",
            _ => "github_app",
        };
        (trigger, "push", "")
    };
    let mut values = Values::new();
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
