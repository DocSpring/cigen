use anyhow::Context;
use serde_yaml::Mapping;
use std::collections::{BTreeMap, BTreeSet};

use crate::config::suggest::closest;
use crate::config::{ConfigError, ErrorCode};

use super::command::CommandDefinition;
use super::install::CigenInstall;
use super::job::Job;
use super::workflow::{WorkflowConditionKind, WorkflowConfig};

/// A loaded config, flattened for generation: every job keyed by its id, with its workflow
/// set. Built by `crate::config::load` from either layout.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CigenConfig {
    /// Providers to generate for
    pub providers: Vec<String>,

    /// Named groups of inputs, referenced from jobs as `@name`
    pub input_groups: BTreeMap<String, Vec<String>>,

    /// Service containers jobs can name
    pub services: Mapping,

    /// Every job, keyed by id
    pub jobs: BTreeMap<String, Job>,

    /// Reusable commands
    pub commands: BTreeMap<String, CommandDefinition>,

    /// Workflow settings, keyed by workflow id
    pub workflows: BTreeMap<String, WorkflowConfig>,

    /// How generated workflows get cigen onto the runner
    pub cigen_install: CigenInstall,

    /// An HTTP pass-record store for `skip: planner` workflows, if the config names one
    pub pass_store: Option<super::PassStoreConfig>,

    /// Top-level keys passed untouched to the GitHub provider
    pub github: Option<Mapping>,

    /// Top-level keys passed untouched to the CircleCI provider
    pub circleci: Option<Mapping>,
}

impl CigenConfig {
    /// The top-level block for one provider, if there is one.
    pub fn provider_block(&self, provider: &str) -> Option<&Mapping> {
        match provider {
            "github" => self.github.as_ref(),
            "circleci" => self.circleci.as_ref(),
            _ => None,
        }
    }

    /// Checks across jobs and workflows. `broken` names jobs that exist but failed to parse,
    /// so naming one in `needs` isn't reported again. Errors carry key paths, not files.
    pub fn validate(&self, broken: &BTreeSet<String>) -> Vec<ConfigError> {
        let mut errors = Vec::new();
        if self.jobs.is_empty() && broken.is_empty() {
            errors.push(
                ConfigError::new(ErrorCode::NoJobs, "the config defines no jobs")
                    .at(&["workflows"])
                    .suggest("Add a job under `workflows.<name>.jobs`."),
            );
        }

        let ids: Vec<&str> = self.jobs.keys().map(String::as_str).collect();
        for (job_id, job) in &self.jobs {
            let workflow = job.workflow.as_deref().unwrap_or_default();
            let at = ["workflows", workflow, "jobs", job_id, "needs"];
            for needed_job in &job.needs {
                if needed_job == job_id {
                    errors.push(
                        ConfigError::new(
                            ErrorCode::NeedsItself,
                            format!("job `{job_id}` needs itself"),
                        )
                        .at(&at)
                        .suggest(format!("Remove `{job_id}` from its `needs`.")),
                    );
                } else if !self.jobs.contains_key(needed_job) && !broken.contains(needed_job) {
                    let error = ConfigError::new(
                        ErrorCode::UnknownNeed,
                        format!("job `{job_id}` needs `{needed_job}`, which isn't a job"),
                    )
                    .at(&at);
                    errors.push(match closest(needed_job, &ids) {
                        Some(close) => error.suggest(format!("did you mean `{close}`?")),
                        None => error.suggest(format!("Job ids: {}.", ids.join(", "))),
                    });
                }
            }
        }

        for (job_id, job) in &self.jobs {
            let has_strategy = job
                .github
                .as_ref()
                .is_some_and(|block| block.contains_key("strategy"));
            if job.matrix.is_some() && has_strategy {
                let workflow = job.workflow.as_deref().unwrap_or_default();
                // Each instance's hash covers its cigen entry alone, so GitHub's entries would
                // share one skip key.
                errors.push(
                    ConfigError::new(ErrorCode::MatrixAndStrategy, format!(
                        "job `{job_id}` has both a cigen `matrix:` and a GitHub `strategy`"
                    ))
                    .at(&["workflows", workflow, "jobs", job_id, "matrix"])
                    .suggest("Use one: put every dimension in `matrix:`, or every one in `github: { strategy: { matrix } }`."),
                );
            }
        }

        for (job_id, job) in &self.jobs {
            errors.extend(reusable_caller_errors(job_id, job));
            errors.extend(container_image_conflict(job_id, job));
        }

        let providers = self.get_providers();
        for (workflow_id, workflow) in &self.workflows {
            for (index, condition) in workflow.run_when.iter().enumerate() {
                let index = index.to_string();
                let at = [
                    "workflows",
                    workflow_id.as_str(),
                    "run_when",
                    index.as_str(),
                ];
                let Some(kind) = condition.kind() else {
                    errors.push(
                        ConfigError::new(
                            ErrorCode::InvalidCondition,
                            "a workflow condition needs a kind",
                        )
                        .at(&at)
                        .suggest("Set one of `parameter`, `variable`, `env` or `expression`."),
                    );
                    continue;
                };
                if kind == WorkflowConditionKind::Expression
                    && condition
                        .expression
                        .as_ref()
                        .is_none_or(|s| s.trim().is_empty())
                {
                    errors.push(
                        ConfigError::new(
                            ErrorCode::InvalidCondition,
                            "the expression condition is empty",
                        )
                        .at(&at)
                        .suggest("Write the expression, or remove the condition."),
                    );
                }

                let target_providers: Vec<&str> =
                    if let Some(provider) = condition.provider.as_deref() {
                        vec![provider]
                    } else {
                        providers.clone()
                    };

                for provider in target_providers {
                    if !provider_supports_condition(provider, Some(kind)) {
                        let supported = match provider {
                            "circleci" => "CircleCI supports `parameter` conditions.",
                            "github" => "GitHub Actions supports `expression` conditions.",
                            _ => "Set `provider:` on the condition to a provider that supports it.",
                        };
                        errors.push(
                            ConfigError::new(
                                ErrorCode::UnsupportedCondition,
                                format!(
                                    "provider `{provider}` doesn't support {} conditions",
                                    kind.name()
                                ),
                            )
                            .at(&at)
                            .suggest(supported),
                        );
                    }
                }
            }
        }

        errors
    }

    /// The glob patterns of an input group, with `@group` references expanded. Fails on an
    /// unknown group or a cycle, so a reference can never be hashed as a literal pattern.
    pub fn input_group_patterns(&self, name: &str) -> anyhow::Result<Vec<String>> {
        let mut patterns = Vec::new();
        self.expand_group(name, &mut Vec::new(), &mut patterns)?;
        Ok(patterns)
    }

    fn expand_group(
        &self,
        name: &str,
        stack: &mut Vec<String>,
        out: &mut Vec<String>,
    ) -> anyhow::Result<()> {
        if stack.iter().any(|seen| seen == name) {
            stack.push(name.to_string());
            anyhow::bail!(
                "Input groups reference each other in a cycle: {}",
                stack.join(" -> ")
            );
        }
        let entries = self
            .input_groups
            .get(name)
            .with_context(|| format!("There's no input group named `{name}`"))?;
        stack.push(name.to_string());
        for entry in entries {
            match entry.strip_prefix('@') {
                Some(inner) => self.expand_group(inner, stack, out)?,
                None => {
                    if !out.contains(entry) {
                        out.push(entry.clone());
                    }
                }
            }
        }
        stack.pop();
        Ok(())
    }

    /// The providers to generate for.
    pub fn get_providers(&self) -> Vec<&str> {
        self.providers.iter().map(String::as_str).collect()
    }
}

fn provider_supports_condition(provider: &str, kind: Option<WorkflowConditionKind>) -> bool {
    let kind = kind.unwrap_or(WorkflowConditionKind::Parameter);
    match provider {
        "circleci" => matches!(kind, WorkflowConditionKind::Parameter),
        "github" => matches!(kind, WorkflowConditionKind::Expression),
        "buildkite" => {
            // Buildkite currently has no workflow condition support; fail explicitly.
            false
        }
        _ => false,
    }
}

/// The keys GitHub allows on a job that calls a reusable workflow, besides `uses`
/// ("Supported keywords for jobs that call a reusable workflow" in GitHub's docs).
const REUSABLE_CALLER_KEYS: &[&str] = &[
    "name",
    "uses",
    "with",
    "secrets",
    "strategy",
    "needs",
    "if",
    "concurrency",
    "permissions",
    "cache-mode",
];

/// A job whose `github:` block has `uses:` calls a reusable workflow: it runs no steps of its
/// own, so it can't have anything only a job with steps has.
fn reusable_caller_errors(job_id: &str, job: &Job) -> Vec<ConfigError> {
    let Some(block) = job
        .github
        .as_ref()
        .filter(|block| block.contains_key("uses"))
    else {
        return Vec::new();
    };
    let workflow = job.workflow.as_deref().unwrap_or_default();
    let cigen_keys = [
        ("steps", !job.steps.is_empty()),
        ("inputs", !job.inputs.is_empty()),
        ("image", job.image != super::job::default_image()),
        ("services", !job.services.is_empty()),
        ("env", !job.env.is_empty()),
        ("checkout", job.checkout.is_some()),
        ("modules", !job.modules.is_empty()),
        ("artifacts", !job.artifacts.is_empty()),
        ("skip", job.skip.is_some()),
    ];
    let mut errors: Vec<ConfigError> = cigen_keys
        .iter()
        .filter(|(_, set)| *set)
        .map(|(key, _)| {
            ConfigError::new(
                ErrorCode::ReusableCaller,
                format!("job `{job_id}` calls a reusable workflow (`github: {{ uses }}`), so it can't have `{key}`"),
            )
            .at(&["workflows", workflow, "jobs", job_id, key])
            .suggest("A job that calls a reusable workflow runs no steps of its own and never skips: put the steps, inputs and the rest in the reusable workflow, or drop `uses:`.")
        })
        .collect();
    for key in block.keys().filter_map(|key| key.as_str()) {
        if !REUSABLE_CALLER_KEYS.contains(&key) {
            errors.push(
                ConfigError::new(
                    ErrorCode::ReusableCaller,
                    format!("job `{job_id}` calls a reusable workflow, and GitHub doesn't allow `{key}` on such a job"),
                )
                .at(&["workflows", workflow, "jobs", job_id, "github", key])
                .suggest(format!("Its `github:` block may have only {}.", REUSABLE_CALLER_KEYS.iter().map(|key| format!("`{key}`")).collect::<Vec<_>>().join(", "))),
            );
        }
    }
    errors
}

/// A job whose `image:` is a container image and whose `github: { container }` names another:
/// GitHub can run it in only one.
fn container_image_conflict(job_id: &str, job: &Job) -> Option<ConfigError> {
    if !super::is_container_image(&job.image) {
        return None;
    }
    let container = job.github.as_ref()?.get("container")?;
    let image = match container {
        serde_yaml::Value::String(image) => image,
        serde_yaml::Value::Mapping(container) => container.get("image")?.as_str()?,
        _ => return None,
    };
    if *image == job.image {
        return None;
    }
    let workflow = job.workflow.as_deref().unwrap_or_default();
    Some(
        ConfigError::new(
            ErrorCode::InvalidValue,
            format!(
                "job `{job_id}` has `image: {}` and `github: {{ container: {{ image: {image} }} }}`, two different images",
                job.image
            ),
        )
        .at(&["workflows", workflow, "jobs", job_id, "github", "container"])
        .suggest("Keep one: drop the container's `image` to run in `image:` with the container's other options, or make them the same image."),
    )
}
