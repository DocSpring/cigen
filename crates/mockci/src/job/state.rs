//! What a job keeps while its steps run: its environment, the step outputs and reports, and
//! whether it failed or was stopped, as the expression scope each step sees.

use super::JobContext;
use crate::actions::PostStep;
use crate::expr::{Scope, Status, Value};
use crate::report::{Outcome, StepReport};
use crate::services::{self, Service};
use crate::workflow::Step;
use std::collections::BTreeMap;

pub(super) struct State {
    /// Variables every runner sets in the process environment. Not in the `env` context.
    pub(super) defaults: BTreeMap<String, String>,
    /// The `env` context: workflow and job `env`, plus what steps wrote to `GITHUB_ENV`.
    pub(super) env: BTreeMap<String, String>,
    pub(super) path: Vec<String>,
    pub(super) steps: BTreeMap<String, Value>,
    pub(super) failed: bool,
    /// The run was cancelled, or the job timed out, while this job ran.
    pub(super) cancelled: bool,
    /// The job's own `timeout-minutes` ran out (`cancelled` is set too).
    pub(super) timed_out: bool,
    pub(super) reports: Vec<StepReport>,
    pub(super) posts: Vec<(String, PostStep)>,
    pub(super) container: Option<String>,
    pub(super) services: BTreeMap<String, Service>,
    /// `runner.os`, from the job's runner label.
    pub(super) runner_os: &'static str,
    /// Background steps that have started, whose work runs at a `wait` or `wait-all`.
    pub(super) pending: Vec<super::background::Pending>,
    /// Every run step's process group, killed when the job ends.
    pub(super) groups: StepGroups,
    /// The environment the job runs in, if its `environment` names one.
    pub(super) environment: Option<String>,
}

/// The process groups of a job's run steps. When the job ends (or fails to run), each is sent
/// `SIGKILL`, as GitHub's runner kills the processes a job's steps left running (`cmd &`, a
/// server never stopped), so none outlives the job.
#[derive(Default)]
pub(super) struct StepGroups(Vec<u32>);

impl StepGroups {
    pub(super) fn add(&mut self, group: Option<u32>) {
        self.0.extend(group);
    }
}

impl Drop for StepGroups {
    fn drop(&mut self) {
        for group in &self.0 {
            crate::shell::signal_group(*group, "KILL");
        }
    }
}

impl State {
    pub(super) fn scope(
        &self,
        ctx: &JobContext,
        github: &Value,
        needs: &Value,
        step_env: &BTreeMap<String, String>,
    ) -> Scope {
        let env = self
            .env
            .iter()
            .chain(step_env)
            .map(|(k, v)| (k.clone(), Value::string(v.clone())));
        let status = if self.failed {
            Status::Failure
        } else if self.cancelled {
            Status::Incomplete
        } else {
            Status::Success
        };
        Scope {
            contexts: Value::object([
                ("github", github.clone()),
                ("env", Value::object(env)),
                ("steps", Value::Object(self.steps.clone())),
                ("needs", needs.clone()),
                (
                    "runner",
                    Value::object([
                        ("os", Value::string(self.runner_os)),
                        ("arch", Value::string("X64")),
                    ]),
                ),
                ("secrets", Value::object(self.secrets(ctx))),
                ("vars", Value::object::<&str>([])),
                ("matrix", Value::object::<&str>([])),
                ("inputs", Value::object::<&str>([])),
                (
                    "job",
                    services::job_context(
                        if self.failed {
                            "failure"
                        } else if self.cancelled {
                            "cancelled"
                        } else {
                            "success"
                        },
                        self.container.as_deref(),
                        &self.services,
                    ),
                ),
            ]),
            status,
            cancelled: self.cancelled,
            workspace: Some(ctx.workspace.clone()),
        }
    }

    /// The `secrets` context: the repository's, with the environment's in place of those of the
    /// same name. A fork pull request's run gets none.
    fn secrets(&self, ctx: &JobContext) -> Vec<(String, Value)> {
        if ctx.sim.is_fork_run(ctx.event) {
            return Vec::new();
        }
        let mut secrets = ctx.sim.secrets.clone();
        if let Some(environment) = self
            .environment
            .as_ref()
            .and_then(|name| ctx.sim.environment_secrets.get(name))
        {
            secrets.extend(environment.clone());
        }
        secrets
            .into_iter()
            .map(|(k, v)| (k, Value::string(v)))
            .collect()
    }

    pub(super) fn record(
        &mut self,
        step: &Step,
        name: String,
        outcome: Outcome,
        conclusion: Outcome,
        log: String,
        outputs: BTreeMap<String, String>,
    ) {
        self.context(step, outcome, conclusion, &outputs);
        self.reports.push(StepReport {
            name,
            id: step.id.clone(),
            outcome,
            conclusion,
            log,
        });
    }

    /// Sets `steps.<id>` for `step`, if it has an id.
    pub(super) fn context(
        &mut self,
        step: &Step,
        outcome: Outcome,
        conclusion: Outcome,
        outputs: &BTreeMap<String, String>,
    ) {
        if let Some(id) = &step.id {
            let outputs = outputs
                .iter()
                .map(|(k, v)| (k.clone(), Value::string(v.clone())));
            self.steps.insert(
                id.clone(),
                Value::object([
                    ("outputs", Value::object(outputs)),
                    ("outcome", Value::string(outcome.as_str())),
                    ("conclusion", Value::string(conclusion.as_str())),
                ]),
            );
        }
    }
}
