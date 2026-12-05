//! Computes job hashes. A job's hash covers its definition, its workflow's settings, what cigen
//! derives for it (`crate::inputs`), its declared inputs, and the hashes of the jobs it `needs`,
//! transitively: a job usually uses what the jobs before it made (an artifact, an output), so a
//! change to one of them must make it run too.

use super::files::FileHasher;
use super::job::{DeclaredInput, DerivedFile, DerivedInputs, DerivedPattern, JobHash, NeededJob};
use super::needs;
use super::pipeline::PipelineValues;
use crate::inputs;
use crate::schema::CigenConfig;
use anyhow::{Context, Result};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::Path;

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

    /// The raw digest of a job another job needs.
    fn digest(&mut self, job_id: &str) -> Result<Vec<u8>> {
        if let Some(digest) = self.done.get(job_id) {
            return Ok(digest.clone());
        }
        self.enter(job_id)?;
        let matrix = self
            .config
            .jobs
            .get(job_id)
            .is_some_and(|job| job.matrix.is_some());
        let digest = if matrix {
            self.instances_digest(job_id)?
        } else {
            self.compute(job_id, None, None)?.0
        };
        self.chain.pop();
        self.done.insert(job_id.to_string(), digest.clone());
        Ok(digest)
    }

    /// A needed cigen `matrix:` job, hashed instance by instance (see `matrix::instances_digest`).
    fn instances_digest(&mut self, job_id: &str) -> Result<Vec<u8>> {
        let (base_dir, chain, pipeline) = (self.base_dir, &self.chain, self.pipeline);
        let files = &mut *self.files;
        let mut image_tags = std::collections::BTreeSet::new();
        let digest = super::matrix::instances_digest(self.config, job_id, |config| {
            let mut hasher = JobHasher::new(config, base_dir, files).with_pipeline_values(pipeline);
            hasher.chain = chain.clone();
            let digest = hasher.compute(job_id, None, None)?.0;
            image_tags.append(&mut hasher.image_tags);
            Ok(digest)
        });
        self.image_tags.append(&mut image_tags);
        digest
    }

    fn enter(&mut self, job_id: &str) -> Result<()> {
        needs::check_chain(&self.chain, job_id)?;
        self.chain.push(job_id.to_string());
        Ok(())
    }

    /// The jobs `job_id` needs as generated: its own `needs`, resolved, and the jobs its stage
    /// brings in.
    fn needs_of(&mut self, job_id: &str) -> Result<Vec<String>> {
        if self.generated_needs.is_none() {
            self.generated_needs = Some(crate::orchestrator::generated_needs(self.config)?);
        }
        let generated = self.generated_needs.as_ref().expect("just worked out");
        Ok(generated
            .get(job_id)
            .map(|needs| needs.iter().cloned().collect())
            .unwrap_or_default())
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
        hasher.update(inputs::canonical_json(job)?.as_bytes());

        // The workflow's settings (environment, provider blocks) can change what the job does.
        let workflow_settings = config
            .workflows
            .get(&workflow)
            .map(inputs::canonical_json)
            .transpose()?
            .unwrap_or_default();
        hasher.update(b"\0workflow\0");
        hasher.update(workflow_settings.as_bytes());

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
            let (digest, found) = self.patterns.hash(pattern, base_dir, self.files)?;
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
            });
            Ok(digest)
        })?;

        super::pipeline::mix(&mut hasher, &pipeline_values);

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
            rust_channels: std::collections::BTreeMap::new(),
            own_rust_channels,
        };
        Ok((digest, explained))
    }

    /// Hashes the job's `inputs` in order, returning each with the files it matched.
    fn declared_inputs(
        &mut self,
        job_id: &str,
        entries: &[String],
        hasher: &mut Sha256,
    ) -> Result<Vec<DeclaredInput>> {
        let mut declared = Vec::new();
        for entry in entries {
            let (tag, name, digest, matched) = match entry.strip_prefix('@') {
                Some(group) => {
                    let mut list = self
                        .config
                        .input_group_patterns(group)
                        .with_context(|| format!("Job '{job_id}' uses `@{group}`"))?;
                    list.sort();
                    let mut group_hasher = Sha256::new();
                    group_hasher.update(group.as_bytes());
                    group_hasher.update([0u8]);
                    if list.is_empty() {
                        group_hasher.update(b"empty-group");
                    }
                    let mut matched = Vec::new();
                    for pattern in &list {
                        let (digest, found) =
                            self.patterns.hash(pattern, self.base_dir, self.files)?;
                        group_hasher.update(pattern.as_bytes());
                        group_hasher.update([0u8]);
                        group_hasher.update(&digest);
                        matched.push(found);
                    }
                    ("group", group, group_hasher.finalize().to_vec(), matched)
                }
                None => {
                    let (digest, found) = self.patterns.hash(entry, self.base_dir, self.files)?;
                    ("pattern", entry.as_str(), digest, vec![found])
                }
            };
            hasher.update(tag.as_bytes());
            hasher.update([0u8]);
            hasher.update(name.as_bytes());
            hasher.update([0u8]);
            hasher.update(&digest);
            declared.push(DeclaredInput {
                entry: entry.clone(),
                patterns: matched,
            });
        }
        Ok(declared)
    }
}
