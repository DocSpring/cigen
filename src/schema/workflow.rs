use anyhow::{Result, anyhow};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_yaml::{Mapping, Value};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
pub struct StageDefinition {
    pub name: String,
    #[serde(default)]
    pub needs: Vec<String>,
}

/// How a workflow's jobs skip work that already passed. GitHub Actions only.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum SkipMode {
    /// Each job looks up its own pass after it starts, and exits early on one
    #[default]
    InJob,
    /// A planner job plans the workflow before any job starts, so a skipped job gets no runner
    Planner,
}

/// A workflow's settings: everything about a workflow except its jobs.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct WorkflowConfig {
    /// Conditions that decide whether the workflow runs
    #[serde(default)]
    pub run_when: Vec<WorkflowCondition>,
    #[serde(default)]
    pub stages: Vec<StageDefinition>,
    #[serde(default)]
    pub stage_prefix: bool,
    #[serde(default)]
    pub default_stage_prefix: bool,
    #[serde(default = "default_stage_prefix_separator")]
    pub stage_prefix_separator: String,
    /// How its jobs skip work that already passed: `in_job` (the default) or `planner`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skip: Option<SkipMode>,
    /// Whether a step cigen refuses to read, with no `trust_inputs`, is an error (`true`) or set
    /// aside with a warning (`false`), for each job that doesn't set its own. Overrides the
    /// project's `strict_inputs`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strict_inputs: Option<bool>,
    /// The machine settings cigen applies first thing on a GitHub-hosted Linux runner, for each
    /// job that doesn't set its own: changes the project's `runner_speedups` key by key
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runner_speedups: Option<super::RunnerSpeedupsSetting>,
    /// On a self-hosted GitHub runner, the mirrors' folder for each job that doesn't set its own:
    /// changes the project's `local_clone` key by key
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_clone: Option<super::LocalCloneSetting>,
    /// With `skip: planner`, the planner's and the gate's settings, in place of the top-level
    /// `planner:`: `{ runs_on: <label or labels> }`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub planner: Option<super::PlannerConfig>,
    /// The runner of each job in the workflow that names none of its own, as GitHub's `runs-on`
    /// takes it: one label or a list of labels. A job with a runner label in `image:` or a
    /// `runs-on` in its `github:` block keeps its own; a job with a container `image:` runs that
    /// container on it. GitHub Actions only; without it, such a job runs on `ubuntu-latest`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runs_on: Option<super::RunnerLabels>,
    /// The toolchains each job that names none of its own (or through a template) hashes the
    /// root lockfiles and pins of, as the job's `toolchains` does (`none` too)
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "super::job::listed_workflow_toolchains"
    )]
    #[schemars(with = "Option<super::job::ToolchainsSchema>")]
    pub toolchains: Option<Vec<String>>,
    /// What starts the workflow, on every provider: `pushes`, `tags`, `pull_requests`,
    /// `schedules` and `manual`. Can't be set with an `on` in the workflow's `github:` block
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub triggers: Option<super::Triggers>,
    /// Keys passed untouched to the GitHub Actions workflow (`on`, `permissions`, ...)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<serde_json::Map<String, serde_json::Value>>")]
    pub github: Option<Mapping>,
    /// Keys passed untouched to the CircleCI workflow
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<serde_json::Map<String, serde_json::Value>>")]
    pub circleci: Option<Mapping>,
}

fn default_stage_prefix_separator() -> String {
    "_".to_string()
}

impl Default for WorkflowConfig {
    fn default() -> Self {
        Self {
            run_when: Vec::new(),
            stages: Vec::new(),
            stage_prefix: false,
            default_stage_prefix: false,
            stage_prefix_separator: default_stage_prefix_separator(),
            skip: None,
            strict_inputs: None,
            runner_speedups: None,
            local_clone: None,
            planner: None,
            runs_on: None,
            toolchains: None,
            triggers: None,
            github: None,
            circleci: None,
        }
    }
}

impl WorkflowConfig {
    pub fn skip_mode(&self) -> SkipMode {
        self.skip.unwrap_or_default()
    }

    /// The workflow's block for one provider, if it has one.
    pub fn provider_block(&self, provider: &str) -> Option<&Mapping> {
        match provider {
            "github" => self.github.as_ref(),
            "circleci" => self.circleci.as_ref(),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Default)]
#[serde(default, deny_unknown_fields)]
pub struct WorkflowCondition {
    pub provider: Option<String>,
    pub parameter: Option<String>,
    pub variable: Option<String>,
    pub env: Option<String>,
    pub expression: Option<String>,
    #[schemars(with = "Option<serde_json::Value>")]
    pub equals: Option<Value>,
}

impl WorkflowCondition {
    pub fn kind(&self) -> Option<WorkflowConditionKind> {
        if self.parameter.is_some() {
            Some(WorkflowConditionKind::Parameter)
        } else if self.variable.is_some() {
            Some(WorkflowConditionKind::Variable)
        } else if self.env.is_some() {
            Some(WorkflowConditionKind::Env)
        } else if self.expression.is_some() {
            Some(WorkflowConditionKind::Expression)
        } else {
            None
        }
    }

    pub fn key(&self) -> Option<&str> {
        if let Some(param) = self.parameter.as_deref() {
            Some(param)
        } else if let Some(var) = self.variable.as_deref() {
            Some(var)
        } else if let Some(env) = self.env.as_deref() {
            Some(env)
        } else {
            None
        }
    }

    pub fn equals_value(&self) -> Value {
        self.equals.clone().unwrap_or(Value::Bool(true))
    }

    pub fn validate(&self) -> Result<()> {
        if self.kind().is_none() {
            return Err(anyhow!(
                "workflow condition must specify one of: parameter, variable, env, expression"
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkflowConditionKind {
    Parameter,
    Variable,
    Env,
    Expression,
}

impl WorkflowConditionKind {
    /// The key that sets this kind of condition.
    pub fn name(self) -> &'static str {
        match self {
            Self::Parameter => "parameter",
            Self::Variable => "variable",
            Self::Env => "env",
            Self::Expression => "expression",
        }
    }
}
