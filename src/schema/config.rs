use anyhow::Context;
use serde_yaml::Mapping;
use std::collections::BTreeMap;

use super::command::CommandDefinition;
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

    /// Validate the configuration
    pub fn validate(&self) -> anyhow::Result<()> {
        // Validate at least one job is defined
        if self.jobs.is_empty() {
            anyhow::bail!("Configuration must define at least one job");
        }

        // Validate job references in needs
        for (job_id, job) in &self.jobs {
            for needed_job in &job.needs {
                if !self.jobs.contains_key(needed_job) {
                    anyhow::bail!(
                        "Job '{}' references unknown job '{}' in needs",
                        job_id,
                        needed_job
                    );
                }
            }

            // Check for self-reference
            if job.needs.contains(job_id) {
                anyhow::bail!("Job '{}' cannot depend on itself", job_id);
            }
        }

        let providers = self.get_providers();
        for (workflow_id, workflow) in &self.workflows {
            for condition in &workflow.run_when {
                condition.validate().with_context(|| {
                    format!(
                        "Invalid condition in workflow '{}': {:?}",
                        workflow_id, condition
                    )
                })?;
                if matches!(condition.kind(), Some(WorkflowConditionKind::Expression))
                    && condition
                        .expression
                        .as_ref()
                        .map(|s| s.trim().is_empty())
                        .unwrap_or(true)
                {
                    anyhow::bail!(
                        "Workflow '{}' has an expression condition with an empty expression",
                        workflow_id
                    );
                }

                let target_providers: Vec<&str> =
                    if let Some(provider) = condition.provider.as_deref() {
                        vec![provider]
                    } else {
                        providers.clone()
                    };

                for provider in target_providers {
                    if !provider_supports_condition(provider, condition.kind()) {
                        anyhow::bail!(
                            "Workflow '{}' uses a {:?} condition that is not supported by provider '{}'",
                            workflow_id,
                            condition.kind().unwrap_or(WorkflowConditionKind::Parameter),
                            provider
                        );
                    }
                }
            }
        }

        Ok(())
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
