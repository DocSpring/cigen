//! The files a job's Ruby and shell scripts load from beyond what it already hashes (#631):
//! `require_relative "lib/format"` in a script a step runs, `. "$(dirname "$0")/lib.sh"` in one
//! its inputs list. Each is hashed as a derived input, so an edit to it reruns the job, and is
//! read in turn for what it loads. A file the job hashes already adds nothing, so a job whose
//! loads all sit inside its inputs hashes as before.

use super::super::job::{DeclaredInput, DerivedFile, DerivedPattern};
use super::JobHasher;
use crate::inputs::loaded::{join, language, loads, may_load, parent};
use anyhow::Result;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The largest file read for its loads: a script is far smaller, and an extensionless file
/// past this (a binary) isn't one.
const MAX_SCANNED: u64 = 1 << 20;

/// The most links followed from one path.
const MAX_LINKS: usize = 40;

/// What each file loads, by the directory of the script whose run reached it (`$0`): held for
/// the run, since the jobs of one workflow share their scripts.
#[derive(Default)]
pub(super) struct Scans {
    files: BTreeMap<(String, Option<String>), Vec<String>>,
}

impl JobHasher<'_, '_> {
    /// Hashes into `hasher` the files that the Ruby and shell files among `hashed` load, that
    /// aren't in `hashed` already, and lists each with the file that loads it.
    pub(super) fn loaded(
        &mut self,
        hashed: &BTreeSet<String>,
        hasher: &mut Sha256,
    ) -> Result<Vec<DerivedFile>> {
        let base_dir = self.base_dir;
        let sources: Vec<&String> = hashed.iter().filter(|path| may_load(path)).collect();
        let unread: Vec<PathBuf> = sources
            .iter()
            .filter(|path| !self.loads.files.contains_key(&((**path).clone(), None)))
            .map(PathBuf::from)
            .collect();
        crate::tree::prefetch(base_dir, &unread)?;
        let mut found: BTreeMap<String, String> = BTreeMap::new();
        // Each file with the directory of the script it was reached from, when that differs.
        let mut queue: Vec<(String, Option<String>)> =
            sources.iter().map(|path| ((*path).clone(), None)).collect();
        let mut scanned: BTreeSet<(String, Option<String>)> = queue.iter().cloned().collect();
        while let Some((source, entry)) = queue.pop() {
            for path in self.scan_loads(&source, entry.as_deref())? {
                let known = hashed.contains(&path) || found.contains_key(&path);
                if !known && !crate::tree::is_file(base_dir, Path::new(&path))? {
                    continue;
                }
                let next_entry = entry.clone().or_else(|| Some(parent(&source).to_string()));
                if may_load(&path) && scanned.insert((path.clone(), next_entry.clone())) {
                    queue.push((path.clone(), next_entry));
                }
                if !known {
                    found.insert(path, source.clone());
                }
            }
        }
        let paths: Vec<PathBuf> = found.keys().map(PathBuf::from).collect();
        self.files.prepare(base_dir, &paths)?;
        let mut out = Vec::new();
        for (path, source) in found {
            let digest = self
                .files
                .hash_file(&base_dir.join(&path), Path::new(&path))?;
            hasher.update(b"\0loaded\0");
            hasher.update(path.as_bytes());
            hasher.update([0u8]);
            hasher.update(&digest);
            out.push(DerivedFile {
                path,
                reason: "loaded",
                by: Some(source),
            });
        }
        Ok(out)
    }

    /// What `source` loads, reached from a script in `entry`: read once per run.
    fn scan_loads(&mut self, source: &str, entry: Option<&str>) -> Result<Vec<String>> {
        let key = (source.to_string(), entry.map(str::to_string));
        if let Some(known) = self.loads.files.get(&key) {
            return Ok(known.clone());
        }
        // A link is read as what it leads to: Ruby loads from the real file's directory, while a
        // shell's `$0` is still the link, so the link's directory counts as the entry's too.
        let (target, entry) = match self.link_target(source) {
            Some(target) if target != source => {
                let entry = entry.map_or_else(|| parent(source).to_string(), str::to_string);
                (Some(target), Some(entry))
            }
            target => (target, entry.map(str::to_string)),
        };
        let found = match target.filter(|target| may_load(target)) {
            Some(target) => {
                // A file this can't read (a blob git can't give) loads nothing cigen can see: its
                // own hashing reports it, and makes the job run.
                let text =
                    crate::tree::read_at_most(self.base_dir, Path::new(&target), MAX_SCANNED)
                        .ok()
                        .flatten()
                        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
                        .unwrap_or_default();
                match language(&target, &text) {
                    Some(language) => loads(&target, &text, language, entry.as_deref()),
                    None => Vec::new(),
                }
            }
            None => Vec::new(),
        };
        self.loads.files.insert(key, found.clone());
        Ok(found)
    }

    /// The project path `path` leads to, following links (their text, which hashing has fetched
    /// already, never a blob): `path` itself when it isn't a link, `None` when a link leaves the
    /// project, goes round in a loop or can't be read.
    fn link_target(&self, path: &str) -> Option<String> {
        let mut path = path.to_string();
        for _ in 0..MAX_LINKS {
            if !crate::tree::is_link(self.base_dir, Path::new(&path)).ok()? {
                return Some(path);
            }
            let text = crate::tree::link_text(self.base_dir, Path::new(&path)).ok()??;
            path = join(parent(&path), text.to_str()?)?;
        }
        None
    }
}

/// Every file a job hashes so far: its declared inputs, its derived patterns and files, and what
/// its Rust sources compile in.
pub(super) fn hashed_files(
    declared: &[DeclaredInput],
    derived_patterns: &[DerivedPattern],
    derived_files: &[String],
    compiled: &[DerivedFile],
) -> BTreeSet<String> {
    declared
        .iter()
        .flat_map(|input| &input.patterns)
        .flat_map(|pattern| &pattern.files)
        .chain(derived_patterns.iter().flat_map(|pattern| &pattern.files))
        .chain(derived_files)
        .chain(compiled.iter().map(|file| &file.path))
        .cloned()
        .collect()
}
