use anyhow::Context;
use serde_yaml::Mapping;
use std::collections::{BTreeMap, BTreeSet};

use crate::config::{ConfigError, ErrorCode};

use super::command::CommandDefinition;
use super::github_job::{container_image_conflict, reusable_caller_errors, unknown_github_keys};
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
    pub input_groups: BTreeMap<String, super::InputList>,

    /// Globs of files no job needs as an input, on purpose (`cigen unclaimed`)
    pub unclaimed: Vec<String>,

    /// The repository's default branch (`default_branch:`), when set
    pub default_branch: Option<String>,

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

    /// The planner's and the gate's settings for every `skip: planner` workflow without its own
    pub planner: Option<super::PlannerConfig>,

    /// The project's `strict_inputs` (`crate::inputs::trust`), which a workflow or job may
    /// override: None is `true`
    pub strict_inputs: Option<bool>,

    /// The project's `runner_speedups` (`super::RunnerSpeedupsSetting`), which a workflow or job
    /// may change key by key: None is every default
    pub runner_speedups: Option<super::RunnerSpeedupsSetting>,

    /// The project's `local_clone` (`super::LocalCloneSetting`), which a workflow or job may
    /// change key by key: None is off
    pub local_clone: Option<super::LocalCloneSetting>,

    /// Settings for running the generated GitHub workflows with `act`
    pub act: Option<super::ActConfig>,
    /// How the setup job chooses each job's placement (`placements:`)
    pub placements: Option<super::PlacementsConfig>,
    /// Commit flags, by name
    pub flags: BTreeMap<String, super::FlagConfig>,

    /// Top-level keys passed untouched to the GitHub provider
    pub github: Option<Mapping>,

    /// `github: { runner_labels }`, taken out of `github` by the loader: the platform each runner
    /// label runs on, by label (`macos-latest` => `macos-arm64`, `schema::mapped_platform`)
    pub runner_labels: BTreeMap<String, String>,

    /// Top-level keys passed untouched to the CircleCI provider
    pub circleci: Option<Mapping>,

    /// A warning for each job template no job extends (set by the loader)
    pub unused_templates: Vec<String>,

    /// `(code, message)`: a warning for each refusal set aside and each `trust_inputs` that
    /// covers nothing (set by the loader, `crate::inputs::trust::report`)
    pub input_warnings: Vec<(&'static str, String)>,

    /// Why the loader didn't split a job's mixed-OS GitHub matrix into a job per entry, by job
    /// id (`crate::config::split_matrix`)
    pub unsplit_matrices: BTreeMap<String, super::Unsplit>,
}

impl CigenConfig {
    /// The repository's default branch: `default_branch:`, else `main`.
    pub fn default_branch(&self) -> &str {
        self.default_branch.as_deref().unwrap_or("main")
    }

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
        let mut errors = super::placement::validate(self);
        if self.jobs.is_empty() && broken.is_empty() {
            errors.push(
                ConfigError::new(ErrorCode::NoJobs, "the config defines no jobs")
                    .at(&["workflows"])
                    .suggest("Add a job under `workflows.<name>.jobs`."),
            );
        }

        errors.extend(super::needs::validate(self, broken));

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

        let providers = self.get_providers();
        for (job_id, job) in &self.jobs {
            errors.extend(reusable_caller_errors(job_id, job));
            errors.extend(unknown_github_keys(job_id, job));
            errors.extend(super::github_job::generated_needs(job_id, job));
            errors.extend(container_image_conflict(job_id, job));
            errors.extend(super::github_runner::runner_platform_error(
                job_id,
                job,
                self.default_runs_on(job),
                &providers,
            ));
        }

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
        for glob in self.input_group_globs(name)? {
            if !patterns.contains(&glob.pattern) {
                patterns.push(glob.pattern);
            }
        }
        Ok(patterns)
    }

    /// Each glob of an input group, with the excludes that apply to it: its own group's, and
    /// those of every group that includes that one on the way down from `name` (a list's
    /// excludes remove files from everything it declares, groups included). The same glob
    /// reached with the same excludes is listed once.
    pub fn input_group_globs(&self, name: &str) -> anyhow::Result<Vec<super::GroupGlob>> {
        let mut out = Vec::new();
        self.expand_group(name, &mut Vec::new(), &[], &mut out)?;
        Ok(out)
    }

    fn expand_group(
        &self,
        name: &str,
        stack: &mut Vec<String>,
        outer: &[super::Excluding],
        out: &mut Vec<super::GroupGlob>,
    ) -> anyhow::Result<()> {
        if stack.iter().any(|seen| seen == name) {
            stack.push(name.to_string());
            anyhow::bail!(
                "Input groups reference each other in a cycle: {}",
                stack.join(" -> ")
            );
        }
        let list = self
            .input_groups
            .get(name)
            .with_context(|| format!("There's no input group named `{name}`"))?;
        stack.push(name.to_string());
        let mut excludes = outer.to_vec();
        excludes.extend(list.exclude.iter().map(|pattern| super::Excluding {
            pattern: pattern.clone(),
            from: format!("@{name}"),
        }));
        for entry in &list.include {
            match entry.strip_prefix('@') {
                Some(inner) => self.expand_group(inner, stack, &excludes, out)?,
                None => {
                    let glob = super::GroupGlob {
                        pattern: entry.clone(),
                        excludes: excludes.clone(),
                    };
                    if !out.contains(&glob) {
                        out.push(glob);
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
