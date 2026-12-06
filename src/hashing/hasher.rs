//! Computes job hashes. A job's hash covers its definition, its workflow's settings, what cigen
//! derives for it (`crate::inputs`), its declared inputs, and the hashes of the jobs it `needs`,
//! transitively: a job usually uses what the jobs before it made (an artifact, an output), so a
//! change to one of them must make it run too.

use super::files::FileHasher;
use super::job::{DerivedFile, DerivedInputs, DerivedPattern, JobHash, NeededJob};
use super::needs;
use super::patterns::Reach;
use super::pipeline::PipelineValues;
use crate::inputs;
use crate::schema::CigenConfig;
use anyhow::{Context, Result};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::Path;

mod declared;
mod needed;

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
    /// Every job's needs as generated, stage needs included (`orchestrator::generated_needs`),
    /// worked out on first use.
    generated_needs: Option<BTreeMap<String, std::collections::BTreeSet<String>>>,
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
            generated_needs: None,
        }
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
        // runner doesn't rerun when the default changes.
        let workflow_settings = config
            .workflows
            .get(&workflow)
            .map(|settings| {
                inputs::canonical_json(&crate::schema::WorkflowConfig {
                    runs_on: None,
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
        let context = super::floating::ImageContext {
            github_entry,
            pipeline: pipeline_values.clone(),
        };
        let derived = super::floating::with_image_context(context, || {
            inputs::derive(config, job_id, base_dir)
        })?;
        super::derived_config::update(&mut hasher, &derived.config);
        for rel in &derived.files {
            let digest = self.files.hash_file(&base_dir.join(rel), Path::new(rel))?;
            hasher.update(b"\0file\0");
            hasher.update(rel.as_bytes());
            hasher.update([0u8]);
            hasher.update(&digest);
        }
        let mut derived_patterns = Vec::new();
        for pattern in &derived.patterns {
            let (digest, found) =
                self.patterns
                    .hash(pattern, Reach::Literal, base_dir, self.files)?;
            hasher.update(b"\0module-input\0");
            hasher.update(pattern.as_bytes());
            hasher.update([0u8]);
            hasher.update(&digest);
            derived_patterns.push(DerivedPattern::new(found));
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

        // The actions cigen writes into the job's generated steps (`crate::actions`), so a pin
        // bump reruns the jobs that use it.
        let module_entries: Vec<&str> = derived
            .config
            .iter()
            .filter(|(label, _)| label.starts_with("module:"))
            .map(|(_, json)| json.as_str())
            .collect();
        let github = config.providers.iter().any(|provider| provider == "github");
        let pins = crate::actions::used_by(crate::actions::ALL, github, &module_entries);
        for (_, uses, _) in &pins {
            hasher.update(b"\0action-pin\0");
            hasher.update(uses.as_bytes());
        }
        if !pins.is_empty() {
            let named: Vec<String> = pins
                .iter()
                .map(|(_, uses, tag)| format!("`{}` {tag}", uses.split('@').next().unwrap_or(uses)))
                .collect();
            also_hashed.push(format!(
                "the actions cigen writes for it: {}",
                named.join(", ")
            ));
        }

        // What each floating pin resolves to now: a new release changes the hash.
        let mut node_releases = std::collections::BTreeMap::new();
        let mut release_outputs = std::collections::BTreeMap::new();
        let mut own_rust_channels = std::collections::BTreeMap::new();
        for pin in &derived.floating {
            let resolution = super::floating::resolve(pin);
            if pin.toolchain == "rust" && super::floating::is_checksum(&resolution.value) {
                // By the toolchain rustup installs: `update-hashes` names its file so.
                own_rust_channels.insert(pin.rust_toolchain(), resolution.value.clone());
            }
            if let Some(release) = &resolution.release {
                node_releases.insert(pin.channel.clone(), release.clone());
                if let Some(output) = &pin.output {
                    release_outputs.insert(output.clone(), release.clone());
                }
            }
            if pin.toolchain == super::floating::IMAGE
                && !matches!(super::floating::ImageRef::parse(&pin.channel), Ok(None))
            {
                self.image_tags.insert(pin.channel.clone());
            }
            if pin.toolchain == super::floating::ACTION {
                self.action_tags.insert(pin.channel.clone());
            }
            hasher.update(b"\0floating\0");
            hasher.update(pin.toolchain.as_bytes());
            hasher.update([0u8]);
            hasher.update(pin.channel.as_bytes());
            hasher.update([0u8]);
            hasher.update(resolution.value.as_bytes());
            also_hashed.push(resolution.described);
        }

        let declared = self.declared_inputs(job_id, &job.inputs, &mut hasher)?;

        // The jobs it needs as generated, its stage's included, each by its whole hash.
        let job_needs = self.needs_of(job_id)?;
        let mut needs = Vec::new();
        needs::hash_needs(job_id, &job_needs, &mut hasher, &mut |need| {
            let digest = self.digest(need)?;
            needs.push(NeededJob {
                job: need.to_string(),
                hash: hex::encode(&digest),
                after: job.after.iter().any(|after| after == need),
            });
            Ok(digest)
        })?;

        super::pipeline::mix(&mut hasher, &pipeline_values);

        // A runner from an expression with a stated platform: what it resolved to in the run,
        // since no file or config text changes when its variable does (`super::runs_on`).
        // A cigen `matrix:` instance's value is its own, keyed by the name it's generated as.
        if job.runner_platform.is_some() {
            let key = job.matrix_instance.as_deref().unwrap_or(job_id);
            also_hashed.push(super::runs_on::mix(&mut hasher, self.pipeline.runs_on(key)));
        }

        let digest = hasher.finalize().to_vec();
        let explained = JobHash {
            job: job_id.to_string(),
            workflow,
            inputs: declared,
            derived: DerivedInputs {
                config: derived.config.into_iter().map(|(label, _)| label).collect(),
                files: derived.files.into_iter().map(DerivedFile::new).collect(),
                patterns: derived_patterns,
            },
            needs,
            also_hashed,
            runs_matrix: job
                .github
                .as_ref()
                .is_some_and(|block| block.contains_key("strategy")),
            matrix_entry: None,
            pipeline_values,
            hash: hex::encode(&digest),
            always_runs: None,
            node_releases,
            release_outputs,
            image_tags: self.image_tags.iter().cloned().collect(),
            action_tags: self.action_tags.iter().cloned().collect(),
            rust_channels: std::collections::BTreeMap::new(),
            own_rust_channels,
            action_refs: std::collections::BTreeMap::new(),
        };
        Ok((digest, explained))
    }
}

/// The job as its hash reads it: everything but `always_run`, which decides only whether the
/// job skips, never what it does, so turning it on or off keeps the passes of the jobs that
/// need it.
fn hashed_json(job: &crate::schema::Job) -> Result<String> {
    let mut value = serde_json::to_value(job)?;
    if let Some(map) = value.as_object_mut() {
        map.remove("always_run");
    }
    inputs::canonical_json(&value)
}
