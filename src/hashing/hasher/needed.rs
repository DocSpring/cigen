//! The jobs a job needs, each hashed whole and once: a needed cigen `matrix:` job instance by
//! instance, and a cycle in `needs` refused.

use super::JobHasher;
use anyhow::Result;

impl JobHasher<'_, '_> {
    /// The raw digest of a job another job needs.
    pub(super) fn digest(&mut self, job_id: &str) -> Result<Vec<u8>> {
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
        let mut action_tags = std::collections::BTreeSet::new();
        let digest = super::super::matrix::instances_digest(self.config, job_id, |config| {
            let mut hasher = JobHasher::new(config, base_dir, files).with_pipeline_values(pipeline);
            hasher.chain = chain.clone();
            let digest = hasher.compute(job_id, None, None)?.0;
            image_tags.append(&mut hasher.image_tags);
            action_tags.append(&mut hasher.action_tags);
            Ok(digest)
        });
        self.image_tags.append(&mut image_tags);
        self.action_tags.append(&mut action_tags);
        digest
    }

    pub(super) fn enter(&mut self, job_id: &str) -> Result<()> {
        super::super::needs::check_chain(&self.chain, job_id)?;
        self.chain.push(job_id.to_string());
        Ok(())
    }

    /// The jobs `job_id` needs as generated: its own `needs`, resolved, and the jobs its stage
    /// brings in.
    pub(super) fn needs_of(&mut self, job_id: &str) -> Result<Vec<String>> {
        if self.generated_needs.is_none() {
            self.generated_needs = Some(crate::orchestrator::generated_needs(self.config)?);
        }
        let generated = self.generated_needs.as_ref().expect("just worked out");
        Ok(generated
            .get(job_id)
            .map(|needs| needs.iter().cloned().collect())
            .unwrap_or_default())
    }
}
