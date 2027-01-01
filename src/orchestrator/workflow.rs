use anyhow::{Context, Result, bail};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::plugin::manager::PluginManager;
use crate::plugin::protocol::{GenerateRequest, PlanRequest};
use crate::schema::CigenConfig;

use super::convert::config_to_proto;
use super::dag::JobDAG;

/// Main orchestrator for the cigen workflow
pub struct WorkflowOrchestrator {
    /// Plugin manager for spawning and communicating with plugins
    plugin_manager: PluginManager,
    /// Base directory for plugin binaries
    plugin_dir: PathBuf,
}

impl WorkflowOrchestrator {
    /// Create a new workflow orchestrator
    pub fn new(plugin_dir: PathBuf) -> Self {
        Self {
            plugin_manager: PluginManager::new(),
            plugin_dir,
        }
    }

    /// Execute the full workflow: detect → plan → generate → merge. `config_file` is the
    /// config's path from the project root (`cigen.yml`, `.cigen`); `project_root` is the
    /// project the config belongs to, which modules read (`rust-toolchain.toml`, lockfiles);
    /// `base_dir` is that project's path from where CI runs the generated steps (`.` for itself).
    pub async fn execute(
        &mut self,
        mut config: CigenConfig,
        config_file: &str,
        project_root: &Path,
        base_dir: &str,
    ) -> Result<GenerationResult> {
        // 1-2. One job per matrix instance, as the plugins receive them
        expand_instances(&mut config)?;

        // 3. Detect which plugins are needed
        let providers = self.detect_providers(&config)?;
        // Warnings only: `generate --check --fast` leaves them out, and the walks they take (#950).
        if !crate::report::skipping_warnings() {
            // Once, not per provider: the rule is the same on GitHub and CircleCI.
            if let Some(provider) = providers
                .iter()
                .find(|provider| matches!(provider.as_str(), "github" | "circleci"))
            {
                crate::skip_flow::warn_no_inputs_needs(&config, provider);
            }
            if providers.iter().any(|provider| provider == "circleci") {
                crate::skip_flow::warn_circleci_windows(&config);
            }
            crate::config::warn_case_collisions(&config, project_root);
            // Once per config id: a matrix job's instances share their steps.
            for message in crate::hashing::every_file::warnings(&config, project_root) {
                crate::report::warn(
                    crate::hashing::every_file::CODE,
                    message.clone(),
                    format!("warning: {message}"),
                );
            }
            for message in crate::hashing::excludes::warnings(&config, project_root)? {
                crate::report::warn(
                    crate::hashing::excludes::CODE,
                    message.clone(),
                    format!("warning: {message}"),
                );
            }
        }

        // 5. Spawn plugins
        let plugin_ids = self.spawn_plugins(&providers).await?;

        // 6. For each plugin, execute plan → generate workflow
        let mut all_fragments = Vec::new();
        for (provider, plugin_id) in providers.iter().zip(&plugin_ids) {
            // Each provider gets its own conversion: its modules' steps and only its own
            // provider blocks.
            let mut provider_config = config.clone();
            crate::modules::expand_jobs(&mut provider_config, provider, project_root)?;
            super::after_checks::check(&provider_config, provider)?;
            super::command_env::check(&provider_config, provider)?;
            let mut proto_schema = config_to_proto(&provider_config, provider, config_file);
            proto_schema.base_dir = base_dir.to_string();
            // Which jobs' hashes meet an action's tag or branch, whose commits a GitHub plan
            // hands them. From the job before its modules expand, as `cigen hash` reads it
            // (`config.jobs` is keyed by the name each instance is generated as).
            if provider == "github" {
                for job in &mut proto_schema.jobs {
                    job.action_refs =
                        crate::inputs::resolves_action_refs(&config, &job.id, project_root);
                }
            }
            // The jobs in each job's hash whose contexts the setup job chooses per pipeline.
            let hashed = crate::config::pipeline_contexts::hashed_jobs(&provider_config)?;
            for job in &mut proto_schema.jobs {
                job.hashed_context_jobs = hashed.get(&job.id).cloned().unwrap_or_default();
            }
            // The needs each job may restore the outputs of while the plan skips them.
            for job in &mut proto_schema.jobs {
                job.restores =
                    super::after_checks::restored_needs(&provider_config, provider, &job.id);
            }
            // Send PlanRequest
            let plan_request = PlanRequest {
                capabilities: vec![],      // TODO: Collect from all plugins
                facts: Default::default(), // TODO: Implement detect phase
                schema: Some(proto_schema.clone()),
                flags: Default::default(),
                repo: None, // TODO: Add repository snapshot
            };

            let plan_result = self
                .plugin_manager
                .send_plan(plugin_id, plan_request)
                .await
                .with_context(|| format!("Failed to send plan request to plugin '{plugin_id}'"))?;

            tracing::info!(
                "Plugin '{}' returned {} resources",
                plugin_id,
                plan_result.resources.len()
            );

            // Send GenerateRequest
            let generate_request = GenerateRequest {
                target: extract_provider_name(plugin_id),
                graph: plan_result.resources,
                work_signatures: Default::default(), // TODO: Compute work signatures
                schema: Some(proto_schema.clone()),
                facts: Default::default(),
            };

            let generate_result = self
                .plugin_manager
                .send_generate(plugin_id, generate_request)
                .await
                .with_context(|| {
                    format!("Failed to send generate request to plugin '{plugin_id}'")
                })?;

            tracing::info!(
                "Plugin '{}' generated {} fragments",
                plugin_id,
                generate_result.fragments.len()
            );

            super::diagnostics::report(plugin_id, &generate_result.diagnostics)?;

            // Collect fragments
            for fragment in generate_result.fragments {
                let merge_strategy = match fragment.strategy() {
                    crate::plugin::protocol::MergeStrategy::Replace => MergeStrategy::Replace,
                    crate::plugin::protocol::MergeStrategy::Merge => MergeStrategy::Merge,
                    crate::plugin::protocol::MergeStrategy::Append => MergeStrategy::Append,
                    _ => MergeStrategy::Replace,
                };

                all_fragments.push(FileFragment {
                    path: fragment.path,
                    content: fragment.content,
                    merge_strategy,
                });
            }
        }

        // 7. Shutdown all plugins
        self.plugin_manager
            .shutdown()
            .await
            .context("Failed to shutdown plugins")?;

        // 8. Merge fragments and write files
        let files = merge_fragments(all_fragments)?;

        Ok(GenerationResult { files })
    }

    /// The providers the configuration targets. A config must name them: generating for
    /// whichever plugin binaries happen to be installed would silently produce extra output.
    fn detect_providers(&self, config: &CigenConfig) -> Result<Vec<String>> {
        if config.providers.is_empty() {
            bail!("No CI provider configured. Add `provider: github` or `provider: circleci`.");
        }
        Ok(config.providers.clone())
    }

    /// Spawn all provider plugins
    async fn spawn_plugins(&mut self, providers: &[String]) -> Result<Vec<String>> {
        let mut plugin_ids = Vec::new();

        for provider in providers {
            let plugin_path = self
                .plugin_dir
                .join(crate::plugin::provider_binary(provider));

            if !plugin_path.is_file() {
                bail!(
                    "No plugin for provider '{provider}': expected an executable at {}. cigen looks \
                     for its providers beside the cigen executable (install.sh puts them there), \
                     or in CIGEN_PLUGIN_DIR.",
                    plugin_path.display()
                );
            }

            let plugin_id = self
                .plugin_manager
                .spawn(&plugin_path)
                .await
                .with_context(|| format!("Failed to spawn plugin for provider '{provider}'"))?;

            plugin_ids.push(plugin_id);
        }

        Ok(plugin_ids)
    }
}

/// Result of configuration generation
#[derive(Debug)]
pub struct GenerationResult {
    /// Generated files (path -> content)
    pub files: BTreeMap<String, String>,
}

/// Fragment merge strategy
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MergeStrategy {
    /// Replace existing file
    Replace,
    /// Merge YAML/JSON structures
    Merge,
    /// Append to existing file
    Append,
}

/// A file fragment from a plugin
#[derive(Debug, Clone)]
pub struct FileFragment {
    /// Relative path to write the file
    pub path: String,
    /// File content
    pub content: String,
    /// How to merge with existing content
    pub merge_strategy: MergeStrategy,
}

/// Extract provider name from plugin ID (e.g., "provider/github" -> "github")
fn extract_provider_name(plugin_id: &str) -> String {
    plugin_id
        .split('/')
        .next_back()
        .unwrap_or(plugin_id)
        .to_string()
}

/// Merge fragments into final files
fn merge_fragments(fragments: Vec<FileFragment>) -> Result<BTreeMap<String, String>> {
    let mut files: BTreeMap<String, String> = BTreeMap::new();

    for fragment in fragments {
        match fragment.merge_strategy {
            MergeStrategy::Replace => {
                // Simply replace any existing content
                files.insert(fragment.path, fragment.content);
            }
            MergeStrategy::Append => {
                // Append to existing content
                let content = files.entry(fragment.path).or_default();
                content.push_str(&fragment.content);
            }
            MergeStrategy::Merge => {
                // TODO: Implement YAML/JSON merging
                // For now, just replace
                files.insert(fragment.path, fragment.content);
            }
        }
    }

    Ok(files)
}

/// Replaces `config.jobs` with one job per instance of each job's matrix, keyed by the name it's
/// generated as, as the provider plugins receive them (and as `cigen plan` reads them).
pub fn expand_instances(config: &mut CigenConfig) -> Result<()> {
    let dag =
        JobDAG::build(config).context("Failed to build dependency graph from job definitions")?;
    let mut expanded_jobs = BTreeMap::new();
    for (instance_id, concrete_job) in dag.jobs() {
        let mut job = concrete_job.job.clone();
        // An instance has no matrix of its own; its hash step passes its entry instead.
        job.matrix = None;
        job.matrix_entry = concrete_job.matrix_values.clone();
        // `cigen hash --job` knows the job by its config id, not the name it's generated as.
        job.config_id = Some(concrete_job.job_id.clone());
        // Ensure stage is set to the concrete stage
        job.stage = Some(concrete_job.stage.clone());

        expanded_jobs.insert(instance_id.clone(), job);
    }
    crate::config::built_images::use_generated_names(&mut expanded_jobs);
    config.jobs = expanded_jobs;
    Ok(())
}

#[cfg(test)]
mod tests;
