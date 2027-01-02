//! Computes job hashes. A job's hash covers its definition, its workflow's settings, what cigen
//! derives for it (`crate::inputs`), its declared inputs, and the hashes of the jobs it `needs`,
//! transitively: a job usually uses what the jobs before it made (an artifact, an output), so a
//! change to one of them must make it run too.

use super::files::FileHasher;
use super::floating::FloatingPin;
use super::job::{DerivedFile, DerivedInputs, JobHash, NeededJob};
use super::needs;
use super::pipeline::PipelineValues;
use crate::inputs;
use crate::schema::CigenConfig;
use anyhow::{Context, Result};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::Path;

mod action_pins;
mod beyond;
mod commands;
mod compiled_in;
mod declared;
mod derive;
mod floating_pins;
pub(super) mod job_json;
mod loaded;
mod needed;
mod tolerating;

use job_json::hashed_json;

/// The format of every hash cigen computes: bumped when a file's digest changes meaning, so a
/// pass recorded under one format is never found under another. 2: files hash by git object ID
/// (fast defaults, PR 1).
pub const HASH_FORMAT: u32 = 2;

pub(super) struct JobHasher<'a, 'f> {
    pub config: &'a CigenConfig,
    pub base_dir: &'a Path,
    pub files: &'f mut FileHasher,
    patterns: super::patterns::PatternHasher,
    /// Digests of the jobs hashed so far, so a job two others need is hashed once.
    done: BTreeMap<String, Vec<u8>>,
    /// The jobs whose hashes are being computed, to catch a cycle in `needs`.
    chain: Vec<String>,
    /// The pipeline values each job uses, mixed into its own digest.
    pipeline: &'a PipelineValues,
    /// The GitHub matrix entry of the job being explained (`--matrix`), for its images only:
    /// a job it needs runs no entry of it.
    github_entry: Option<serde_json::Map<String, serde_json::Value>>,
    /// The image tags (not digests) of every job hashed so far, the needed jobs' included.
    image_tags: std::collections::BTreeSet<String>,
    /// The actions by tag or branch (not commit) of every job hashed so far, needed jobs' included.
    action_tags: std::collections::BTreeSet<String>,
    /// The values used once (a pin cigen can't hash, `floating::unresolved`) of every job hashed
    /// so far, needed jobs' included, as `explain` describes them: no later hash can match.
    used_once: std::collections::BTreeSet<String>,
    /// Every job's needs as generated, stage needs included (`orchestrator::generated_needs`),
    /// worked out on first use.
    generated_needs: Option<BTreeMap<String, std::collections::BTreeSet<String>>>,
    /// What each Rust source compiles in, read once per run (`compiled_in`)
    scans: compiled_in::Scans,
    /// What each Ruby or shell file loads, read once per run (`loaded`)
    loads: loaded::Scans,
    /// The job whose generated workflow is older than its config, and why (#671,
    /// `super::definition`): its hash holds a value used once.
    stale: Option<(String, String)>,
}

impl<'a, 'f> JobHasher<'a, 'f> {
    pub fn new(config: &'a CigenConfig, base_dir: &'a Path, files: &'f mut FileHasher) -> Self {
        Self {
            config,
            base_dir,
            files,
            patterns: Default::default(),
            done: BTreeMap::new(),
            chain: Vec::new(),
            pipeline: &super::pipeline::NONE,
            github_entry: None,
            image_tags: Default::default(),
            action_tags: Default::default(),
            used_once: Default::default(),
            generated_needs: None,
            scans: Default::default(),
            loads: Default::default(),
            stale: None,
        }
    }

    /// Makes `job_id`'s hash a value used once, for `reason`: its generated workflow is older
    /// than its config (`super::definition`).
    pub fn with_stale_definition(mut self, stale: Option<(String, String)>) -> Self {
        self.stale = stale;
        self
    }

    /// Fills `${{ matrix.<key> }}` in the explained job's images from `entry`.
    pub fn with_github_matrix_entry(
        mut self,
        entry: Option<serde_json::Map<String, serde_json::Value>>,
    ) -> Self {
        self.github_entry = entry;
        self
    }

    /// Mixes the pipeline values each job uses into its digest.
    pub fn with_pipeline_values(mut self, pipeline: &'a PipelineValues) -> Self {
        self.pipeline = pipeline;
        self
    }

    /// `job_id`'s hash and what went into it. `generated_modules` is the modules digest its CI
    /// config was generated with (`--modules-digest`); the jobs it needs are hashed with the
    /// digest this cigen computes.
    pub fn explain(
        &mut self,
        job_id: &str,
        generated_modules: Option<&str>,
    ) -> Result<(Vec<u8>, JobHash)> {
        self.enter(job_id)?;
        let entry = self.github_entry.clone();
        let explained = self.compute(job_id, generated_modules, entry)?;
        self.chain.pop();
        Ok(explained)
    }

    fn compute(
        &mut self,
        job_id: &str,
        generated: Option<&str>,
        github_entry: Option<serde_json::Map<String, serde_json::Value>>,
    ) -> Result<(Vec<u8>, JobHash)> {
        let config = self.config;
        let base_dir = self.base_dir;
        let job = config
            .jobs
            .get(job_id)
            .with_context(|| format!("job `{job_id}` isn't defined"))?;
        let workflow = job.workflow.clone().unwrap_or_else(|| "ci".to_string());

        let mut hasher = Sha256::new();
        // The version covers what a release decides for a job: the CircleCI provider's default
        // image (`SETUP_IMAGE`), install steps, module expansions. Don't drop it.
        hasher.update(env!("CARGO_PKG_VERSION").as_bytes());
        // What a file's digest means (`files.rs`): builds between releases share a version.
        hasher.update(b"\0hash-format\0");
        hasher.update(HASH_FORMAT.to_string().as_bytes());
        hasher.update([0u8]);
        hasher.update(job_id.as_bytes());
        hasher.update([0u8]);
        hasher.update(workflow.as_bytes());
        hasher.update([0u8]);
        // A services module's registry login stays out (see `services::hashed_job`), and so
        // does `always_run` (see `hashed_json`).
        let hashed = crate::modules::services::hashed_job(job);
        hasher.update(hashed_json(hashed.as_ref())?.as_bytes());

        // The workflow's settings (environment, provider blocks) can change what the job does.
        // Its `runs_on` goes only into the jobs that run on it, below: a job that names its own
        // runner doesn't rerun when the default changes. Its `runner_speedups` change only how
        // fast the job runs (`hashed_json`), and its `local_clone` only where the checkout's
        // objects come from: the commit it checks out is the same.
        let workflow_settings = config
            .workflows
            .get(&workflow)
            .map(|settings| {
                inputs::canonical_json(&crate::schema::WorkflowConfig {
                    runs_on: None,
                    runner_speedups: None,
                    local_clone: None,
                    ..settings.clone()
                })
            })
            .transpose()?
            .unwrap_or_default();
        hasher.update(b"\0workflow\0");
        hasher.update(workflow_settings.as_bytes());
        let default_runner = config.default_runs_on(job);
        if let Some(runner) = default_runner {
            hasher.update(b"\0default-runs-on\0");
            hasher.update(inputs::canonical_json(runner)?.as_bytes());
        }

        // The job's images are filled in with its own matrix entry and pipeline values.
        let pipeline_values = self.pipeline.used_by(job_id)?;
        // Its command inputs fill in an image reference made of them (#806).
        let commands = self.resolve_commands(job_id, &job.inputs)?;
        let context = super::floating::ImageContext {
            github_entry,
            pipeline: pipeline_values.clone(),
            commands: commands.values(),
        };
        let derived = derive::derived(config, job_id, base_dir, context)?;
        // A file git can't give makes this job's hash a value used once (`hasher/tolerating.rs`).
        let (derived_patterns, mut unreadable) =
            self.tolerating(|this| this.hash_derived(base_dir, job, &derived, &mut hasher));
        let derived_patterns = derived_patterns?;
        if let Some((stale, reason)) = &self.stale
            && stale == job_id
        {
            unreadable.push(reason.clone());
        }

        let mut also_hashed = vec![
            format!("cigen {}", env!("CARGO_PKG_VERSION")),
            format!("the job's definition (workflows.{workflow}.jobs.{job_id})"),
            format!("the settings of workflow `{workflow}`"),
        ];
        if default_runner.is_some() {
            also_hashed.push(format!(
                "the runner it takes from workflow `{workflow}` (`runs_on`)"
            ));
        }
        let modules_digest = match generated {
            Some(generated) => {
                super::job::warn_on_stale_modules(job_id, generated, &derived.modules_digest);
                generated
            }
            None => derived.modules_digest.as_str(),
        };
        if generated.is_some() || !modules_digest.is_empty() {
            hasher.update(b"\0modules-digest\0");
            hasher.update(modules_digest.as_bytes());
            also_hashed.push(format!(
                "the digest of the job's modules ({modules_digest})"
            ));
        }

        // The actions cigen writes into the job's generated steps (`crate::actions`).
        action_pins::update(&mut hasher, config, &derived.config, &mut also_hashed);

        // What each floating pin resolves to now: a new release changes the hash.
        let resolved = self.mix_floating(&derived.floating, &mut hasher, &mut also_hashed);

        let (declared, more) =
            self.tolerating(|this| this.declared_inputs(job_id, &job.inputs, &mut hasher));
        let declared = declared?;
        unreadable.extend(more);
        // What its Rust sources compile in and its scripts load, beyond those files.
        let (beyond, more) = self.beyond_inputs(
            &declared,
            &derived_patterns,
            &derived.files,
            &derived.submodules,
            job,
            &mut hasher,
        )?;
        unreadable.extend(more);
        let unreadable: Vec<FloatingPin> = unreadable
            .into_iter()
            .map(FloatingPin::unhashable)
            .collect();
        self.mix_floating(&unreadable, &mut hasher, &mut also_hashed);

        // What each command input printed (#242): a new output changes the hash.
        let command_env = self.mix_commands(commands, &mut hasher, &mut also_hashed);

        // The jobs it needs as generated, its stage's included, each by its whole hash.
        let job_needs = self.needs_of(job_id)?;
        let mut needs = Vec::new();
        needs::hash_needs(job_id, &job_needs, &mut hasher, &mut |need| {
            let digest = self.digest(need)?;
            needs.push(NeededJob {
                job: need.to_string(),
                hash: hex::encode(&digest),
                after: job.after.iter().any(|after| after == need),
                after_all: job.after_all_added.iter().any(|added| added == need),
            });
            Ok(digest)
        })?;

        super::pipeline::mix(&mut hasher, &pipeline_values);

        // A runner from an expression with a stated platform: what it resolved to in the run,
        // since no file or config text changes when its variable does (`super::runs_on`).
        // A cigen `matrix:` instance's value is its own, keyed by the name it's generated as.
        // A runner from an expression with no stated platform: its value when the step passes
        // one (STATUS known problem 46), and nothing otherwise, as a job never planned is
        // hashed alike by every step that passes it.
        let key = job.matrix_instance.as_deref().unwrap_or(job_id);
        if job.runner_platform.is_some() || self.pipeline.runs_on(key).is_some() {
            also_hashed.push(super::runs_on::mix(&mut hasher, self.pipeline.runs_on(key)));
        }
        // Only an untrusted context with `when:` is hashed (#1131): a job whose contexts with
        // `when:` are all trusted hashes alike in every pipeline, and its hash step reads no list.
        if crate::config::pipeline_contexts::hashes_choice(job) {
            also_hashed.push(super::pipeline_contexts::mix(
                &mut hasher,
                job_id,
                job,
                self.pipeline.contexts(job_id),
            )?);
        }

        let digest = hasher.finalize().to_vec();
        let explained = JobHash {
            job: job_id.to_string(),
            workflow,
            inputs: declared,
            derived: DerivedInputs {
                config: derived.config.into_iter().map(|(label, _)| label).collect(),
                files: (derived.files.into_iter())
                    .map(|path| DerivedFile::new(path, &derived.submodules))
                    .chain(beyond)
                    .collect(),
                patterns: derived_patterns,
                toolchains: derived.narrowing.reported(),
                refusals: derived.refusals,
                docker_contexts: derived.docker_contexts,
            },
            needs,
            also_hashed,
            runs_matrix: job
                .github
                .as_ref()
                .is_some_and(|block| block.contains_key("strategy")),
            matrix_entry: None,
            unit_hash: None,
            pipeline_values,
            hash: hex::encode(&digest),
            templates: Vec::new(),
            always_runs: None,
            node_releases: resolved.node_releases,
            release_outputs: resolved.release_outputs,
            image_tags: self.image_tags.iter().cloned().collect(),
            action_tags: self.action_tags.iter().cloned().collect(),
            used_once: self.used_once.iter().cloned().collect(),
            rust_channels: std::collections::BTreeMap::new(),
            own_rust_channels: resolved.own_rust_channels,
            action_refs: std::collections::BTreeMap::new(),
            command_outputs: std::collections::BTreeMap::new(),
            command_env,
        };
        Ok((digest, explained))
    }
}
