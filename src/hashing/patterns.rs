//! Pattern digests for job hashes: each pattern listed and hashed once per run.

use super::files::FileHasher;
use super::job::{ExcludedFiles, PatternFiles, Submodule};
use crate::pathspec::{
    list_derived_with_links, list_files, list_inputs_with_links, submodule_pins,
};
use crate::schema::Excluding;
use anyhow::Result;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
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
    cases: BTreeMap<PathBuf, std::sync::Arc<crate::pathspec::CaseCheck>>,
}

impl PatternHasher {
    /// The project's files for checking input case, listed once.
    pub(super) fn case_check(&mut self, base_dir: &Path) -> Result<&crate::pathspec::CaseCheck> {
        if !self.cases.contains_key(base_dir) {
            // In a replay, the one loading the commit's config made (`pathspec::Snapshot`).
            self.cases.insert(
                base_dir.to_path_buf(),
                crate::pathspec::CaseCheck::current(base_dir)?,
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
        let listed = match reach {
            Reach::IntoSubmodules => list_inputs_with_links(base_dir, pattern)?,
            Reach::Literal => list_derived_with_links(base_dir, pattern)?,
        };
        let result = self.digest(pattern, &listed.files, &listed.links, base_dir, files)?;
        self.done.insert(key, result.clone());
        Ok(result)
    }

    /// [`hash`](Self::hash) for a pattern the user wrote, less what `excludes` match (#346).
    /// An exclude matches as `list_files` does, by each file's own path: not through links to
    /// directories, where it could drop a file the include names by its own path (#524's
    /// review), and a submodule only by its own path or a directory above it, never by reaching
    /// inside. With no excludes it is `hash`, digest and all.
    pub(super) fn hash_excluding(
        &mut self,
        pattern: &str,
        excludes: &[Excluding],
        base_dir: &Path,
        files: &mut FileHasher,
    ) -> Result<(Vec<u8>, PatternFiles)> {
        if excludes.is_empty() {
            return self.hash(pattern, Reach::IntoSubmodules, base_dir, files);
        }
        let with_links = list_inputs_with_links(base_dir, pattern)?;
        let listed = with_links.files;
        let mut matched = listed.clone();
        let mut removed = Vec::new();
        for exclude in excludes {
            let out: BTreeSet<PathBuf> = list_files(base_dir, &exclude.pattern)?
                .into_iter()
                .collect();
            // Every file the exclude covers, even one another exclude took first: a job's
            // exclude that overlaps its group's still removes something.
            let took = listed
                .iter()
                .filter(|rel| out.contains(*rel))
                .map(|rel| crate::pathspec::slash(rel))
                .collect();
            matched.retain(|rel| !out.contains(rel));
            removed.push(ExcludedFiles {
                pattern: exclude.pattern.clone(),
                from: exclude.from.clone(),
                files: took,
            });
        }
        let (digest, mut found) =
            self.digest(pattern, &matched, &with_links.links, base_dir, files)?;
        found.excluded = removed;
        // The excludes are hashed too, so lists that leave the same files but say different
        // things don't share a digest.
        let mut aggregate = Sha256::new();
        aggregate.update(&digest);
        for exclude in excludes {
            aggregate.update(b"exclude\0");
            aggregate.update(exclude.pattern.as_bytes());
            aggregate.update([0u8]);
        }
        Ok((aggregate.finalize().to_vec(), found))
    }

    /// The digest of `matched`, the files and submodules `pattern` stands for, and of `links`,
    /// the links to directories whose text counts with them (#539): each path and text, after
    /// the files, and nothing when there are none, so other patterns hash as before.
    fn digest(
        &mut self,
        pattern: &str,
        matched: &[PathBuf],
        links: &[(String, String)],
        base_dir: &Path,
        files: &mut FileHasher,
    ) -> Result<(Vec<u8>, PatternFiles)> {
        let mut aggregate = Sha256::new();
        if matched.is_empty() {
            aggregate.update(b"empty");
        }
        files.prepare(base_dir, matched)?;
        for rel in matched {
            let digest = files.hash_file(&base_dir.join(rel), rel)?;
            aggregate.update(crate::pathspec::slash(rel).as_bytes());
            aggregate.update([0u8]);
            aggregate.update(&digest);
        }
        for (link, text) in links {
            aggregate.update(b"link\0");
            aggregate.update(link.as_bytes());
            aggregate.update([0u8]);
            aggregate.update(text.as_bytes());
            aggregate.update([0u8]);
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
            excluded: Vec::new(),
            links: links
                .iter()
                .map(|(link, text)| format!("{link} -> {text}"))
                .collect(),
        };
        for rel in matched {
            let path = crate::pathspec::slash(rel);
            match pins.get(rel) {
                Some(pin) => found.submodules.push(Submodule {
                    path,
                    pin: pin.clone(),
                }),
                None => found.files.push(path),
            }
        }
        Ok((aggregate.finalize().to_vec(), found))
    }
}
