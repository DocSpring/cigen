//! A job's declared `inputs`, hashed in order: each pattern, or each pattern of an `@group`.

use super::super::job::DeclaredInput;
use super::JobHasher;
use crate::schema::{Excluding, InputList};
use anyhow::{Context, Result};
use sha2::{Digest, Sha256};

impl JobHasher<'_, '_> {
    /// Hashes the job's `inputs` in order, returning each with the files it matched.
    pub(super) fn declared_inputs(
        &mut self,
        job_id: &str,
        inputs: &InputList,
        hasher: &mut Sha256,
    ) -> Result<Vec<DeclaredInput>> {
        // The job's own excludes remove files from everything it declares, groups included.
        let own: Vec<Excluding> = inputs
            .exclude
            .iter()
            .map(|pattern| Excluding {
                pattern: pattern.clone(),
                from: "inputs".to_string(),
            })
            .collect();
        let mut declared = Vec::new();
        for entry in &inputs.include {
            let (tag, name, digest, matched) = match entry.strip_prefix('@') {
                Some(group) => {
                    let mut list = self
                        .config
                        .input_group_globs(group)
                        .with_context(|| format!("Job '{job_id}' uses `@{group}`"))?;
                    list.sort_by(|a, b| a.pattern.cmp(&b.pattern));
                    let mut group_hasher = Sha256::new();
                    group_hasher.update(group.as_bytes());
                    group_hasher.update([0u8]);
                    if list.is_empty() {
                        group_hasher.update(b"empty-group");
                    }
                    let mut matched = Vec::new();
                    for glob in &list {
                        let mut excludes = glob.excludes.clone();
                        excludes.extend(own.iter().cloned());
                        let (digest, found) = self.patterns.hash_excluding(
                            &glob.pattern,
                            &excludes,
                            self.base_dir,
                            self.files,
                        )?;
                        group_hasher.update(glob.pattern.as_bytes());
                        group_hasher.update([0u8]);
                        group_hasher.update(&digest);
                        matched.push(found);
                    }
                    ("group", group, group_hasher.finalize().to_vec(), matched)
                }
                None => {
                    let (digest, found) =
                        self.patterns
                            .hash_excluding(entry, &own, self.base_dir, self.files)?;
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
        // A pattern that matched nothing may be a file's name in another case, which Windows and
        // macOS would open (#301): checked with the job's other patterns, and only then, so a
        // job whose patterns all match lists nothing more.
        let found: Vec<&super::super::job::PatternFiles> =
            declared.iter().flat_map(|input| &input.patterns).collect();
        if found
            .iter()
            .any(|f| f.files.is_empty() && f.submodules.is_empty())
        {
            let patterns: Vec<&str> = found.iter().map(|f| f.pattern.as_str()).collect();
            self.patterns
                .case_check(self.base_dir)?
                .check(&patterns)
                .with_context(|| format!("Job '{job_id}' inputs"))?;
        }
        Ok(declared)
    }
}
