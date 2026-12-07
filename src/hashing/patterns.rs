//! Pattern digests for job hashes: each pattern listed and hashed once per run.

use super::files::FileHasher;
use super::job::{PatternFiles, Submodule};
use crate::pathspec::{list_derived, list_inputs, submodule_pins};
use anyhow::Result;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Which submodules a pattern counts.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Reach {
    /// Every submodule it could match a path inside, by its pin: a pattern the user wrote.
    IntoSubmodules,
    /// Only a submodule it matches, or that its literal leading segments reach inside: a
    /// pattern cigen adds (`**/package.json`, a module's lockfiles), which would otherwise rerun
    /// every job on any pin move.
    Literal,
}

/// Pattern digests, each pattern listed and hashed once per run.
#[derive(Default)]
pub(super) struct PatternHasher {
    done: BTreeMap<(String, Reach), (Vec<u8>, PatternFiles)>,
    /// Each project's submodules and their pins, read once.
    pins: BTreeMap<PathBuf, BTreeMap<PathBuf, String>>,
    /// Each project's files, read once, for checking input case.
    cases: BTreeMap<PathBuf, crate::pathspec::CaseCheck>,
}

impl PatternHasher {
    /// The project's files for checking input case, listed once.
    pub(super) fn case_check(&mut self, base_dir: &Path) -> Result<&crate::pathspec::CaseCheck> {
        if !self.cases.contains_key(base_dir) {
            self.cases.insert(
                base_dir.to_path_buf(),
                crate::pathspec::CaseCheck::new(base_dir)?,
            );
        }
        Ok(&self.cases[base_dir])
    }

    pub(super) fn hash(
        &mut self,
        pattern: &str,
        reach: Reach,
        base_dir: &Path,
        files: &mut FileHasher,
    ) -> Result<(Vec<u8>, PatternFiles)> {
        let key = (pattern.to_string(), reach);
        if let Some(done) = self.done.get(&key) {
            return Ok(done.clone());
        }
        let matched = match reach {
            Reach::IntoSubmodules => list_inputs(base_dir, pattern)?,
            Reach::Literal => list_derived(base_dir, pattern)?,
        };
        let mut aggregate = Sha256::new();
        if matched.is_empty() {
            aggregate.update(b"empty");
        }
        for rel in &matched {
            let digest = files.hash_file(&base_dir.join(rel), rel)?;
            aggregate.update(crate::pathspec::slash(rel).as_bytes());
            aggregate.update([0u8]);
            aggregate.update(&digest);
        }
        if !self.pins.contains_key(base_dir) {
            self.pins
                .insert(base_dir.to_path_buf(), submodule_pins(base_dir)?);
        }
        let pins = &self.pins[base_dir];
        let mut found = PatternFiles {
            pattern: pattern.to_string(),
            files: Vec::new(),
            submodules: Vec::new(),
        };
        for rel in &matched {
            let path = crate::pathspec::slash(rel);
            match pins.get(rel) {
                Some(pin) => found.submodules.push(Submodule {
                    path,
                    pin: pin.clone(),
                }),
                None => found.files.push(path),
            }
        }
        let result = (aggregate.finalize().to_vec(), found);
        self.done.insert(key, result.clone());
        Ok(result)
    }
}
