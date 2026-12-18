//! The parts of a job's hash that read its files, run so a file git can't give (a blob a partial
//! clone couldn't fetch, a left-out link git can't give) makes the hash a value used once
//! rather than failing it (`files/unreadable.rs`).

use super::super::job::DerivedPattern;
use super::super::patterns::Reach;
use super::JobHasher;
use crate::inputs::Derived;
use crate::schema::Job;
use anyhow::Result;
use sha2::{Digest, Sha256};
use std::path::Path;

impl JobHasher<'_, '_> {
    /// Runs `hash` with unreadable files tolerated, and returns its result with the reasons it
    /// met, which the caller mixes in as values used once. The file hasher goes back to its
    /// earlier state however `hash` returns, an error included, so no later caller gets a
    /// placeholder digest without being told.
    pub(super) fn tolerating<T>(
        &mut self,
        hash: impl FnOnce(&mut Self) -> Result<T>,
    ) -> (Result<T>, Vec<String>) {
        let before = self.files.tolerate_unreadable();
        let result = hash(self);
        let met = self.files.stop_tolerating(before);
        (result, met)
    }

    /// Mixes the files and patterns the job's modules and steps derive into `hasher`.
    pub(super) fn hash_derived(
        &mut self,
        base_dir: &Path,
        job: &Job,
        derived: &Derived,
        hasher: &mut Sha256,
    ) -> Result<Vec<DerivedPattern>> {
        super::super::derived_config::update(hasher, &derived.config);
        let files: Vec<std::path::PathBuf> =
            derived.files.iter().map(std::path::PathBuf::from).collect();
        self.files.prepare(base_dir, &files)?;
        for rel in &derived.files {
            let digest = self.files.hash_file(&base_dir.join(rel), Path::new(rel))?;
            hasher.update(b"\0file\0");
            hasher.update(rel.as_bytes());
            hasher.update([0u8]);
            hasher.update(&digest);
        }
        let mut patterns = Vec::new();
        for pattern in &derived.patterns {
            let (digest, found) =
                self.patterns
                    .hash(pattern, Reach::Literal, base_dir, self.files)?;
            hasher.update(b"\0module-input\0");
            hasher.update(pattern.as_bytes());
            hasher.update([0u8]);
            hasher.update(&digest);
            let mut listed = DerivedPattern::new(found);
            if let Some(from) = derived.step_patterns.get(pattern) {
                listed.reason = from.reason;
                listed.step = from.step.clone();
            } else if listed.reason == "from a module" {
                listed.modules = job.modules.iter().map(|m| m.name.clone()).collect();
            }
            patterns.push(listed);
        }
        Ok(patterns)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hashing::FileHasher;

    /// An error part-way leaves the file hasher as it found it: a later caller that doesn't
    /// tolerate unreadable files is never handed a placeholder.
    #[test]
    fn an_error_inside_restores_the_file_hasher() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("cigen.yml"),
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      docs:\n        steps:\n          - run: echo docs\n",
        )
        .unwrap();
        let config = crate::config::load_for(&dir.path().join("cigen.yml"), dir.path()).unwrap();
        let mut files = FileHasher::new(None);
        let mut hasher = JobHasher::new(&config, dir.path(), &mut files);
        for outer in [false, true] {
            if outer {
                hasher.files.tolerate_unreadable();
            }
            let (result, _) = hasher.tolerating(|this| -> Result<()> {
                assert!(this.files.tolerates_unreadable());
                anyhow::bail!("failed part-way")
            });
            assert!(result.is_err());
            assert_eq!(hasher.files.tolerates_unreadable(), outer);
            let (result, _) = hasher.tolerating(|_| Ok(()));
            assert!(result.is_ok());
            assert_eq!(hasher.files.tolerates_unreadable(), outer);
        }
    }
}
