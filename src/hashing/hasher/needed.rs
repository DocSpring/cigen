//! The jobs a job needs, each hashed whole and once: a needed cigen `matrix:` job instance by
//! instance (or the instances it waits for, when that's not all of them), and a cycle in
//! `needs` refused.

use super::JobHasher;
use anyhow::Result;

impl JobHasher<'_, '_> {
    /// The raw digest of a job another job needs.
    pub(super) fn digest(&mut self, job_id: &str) -> Result<Vec<u8>> {
        if let Some(digest) = self.done.get(job_id) {
            return Ok(digest.clone());
        }
        self.enter(job_id)?;
        let digest = match self.config.jobs.get(job_id) {
            Some(job) if job.matrix.is_some() => self.instances_digest(job_id)?,
            Some(_) => self.compute(job_id, None, None)?.0,
            // Not a job: one instance of a matrix job, which a job waits for alone.
            None => self.instance_digest(job_id)?,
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
        let mut action_tags = std::collections::BTreeSet::new();
        let mut used_once = std::collections::BTreeSet::new();
        let digest = super::super::matrix::instances_digest(self.config, job_id, |config| {
            let mut hasher = JobHasher::new(config, base_dir, files).with_pipeline_values(pipeline);
            hasher.chain = chain.clone();
            let digest = hasher.compute(job_id, None, None)?.0;
            image_tags.append(&mut hasher.image_tags);
            action_tags.append(&mut hasher.action_tags);
            used_once.append(&mut hasher.used_once);
            Ok(digest)
        });
        self.image_tags.append(&mut image_tags);
        self.action_tags.append(&mut action_tags);
        self.used_once.append(&mut used_once);
        digest
    }

    /// One instance of a cigen `matrix:` job, by the name it's generated as, hashed as its own
    /// hash step hashes it (see `matrix::instance_digest`).
    fn instance_digest(&mut self, instance: &str) -> Result<Vec<u8>> {
        let (base_dir, chain, pipeline) = (self.base_dir, &self.chain, self.pipeline);
        let files = &mut *self.files;
        let mut image_tags = std::collections::BTreeSet::new();
        let mut action_tags = std::collections::BTreeSet::new();
        let mut used_once = std::collections::BTreeSet::new();
        let digest =
            super::super::matrix::instance_digest(self.config, instance, |config, job_id| {
                let mut hasher =
                    JobHasher::new(config, base_dir, files).with_pipeline_values(pipeline);
                hasher.chain = chain.clone();
                let digest = hasher.compute(job_id, None, None)?.0;
                image_tags.append(&mut hasher.image_tags);
                action_tags.append(&mut hasher.action_tags);
                used_once.append(&mut hasher.used_once);
                Ok(digest)
            });
        self.image_tags.append(&mut image_tags);
        self.action_tags.append(&mut action_tags);
        self.used_once.append(&mut used_once);
        digest
    }

    pub(super) fn enter(&mut self, job_id: &str) -> Result<()> {
        super::super::needs::check_chain(&self.chain, job_id)?;
        self.chain.push(job_id.to_string());
        Ok(())
    }

    /// The jobs `job_id` needs as generated: its own `needs`, resolved, and the jobs its stage
    /// brings in. A matrix job it waits for only some instances of is named by those instances
    /// (`orchestrator::hashed_needs`).
    pub(super) fn needs_of(&mut self, job_id: &str) -> Result<Vec<String>> {
        if self.generated_needs.is_none() {
            self.generated_needs = Some(crate::orchestrator::hashed_needs(self.config)?);
        }
        let generated = self.generated_needs.as_ref().expect("just worked out");
        Ok(generated
            .get(job_id)
            .map(|needs| needs.iter().cloned().collect())
            .unwrap_or_default())
    }
}
