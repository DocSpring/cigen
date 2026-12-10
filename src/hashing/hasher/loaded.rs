//! The files a job's Ruby and shell scripts load from beyond what it already hashes (#631):
//! `require_relative "lib/format"` in a script a step runs, `. "$(dirname "$0")/lib.sh"` in one
//! its inputs name. Each is hashed as a derived input, so an edit to it reruns the job, and is
//! read in turn for what it loads. A file the job hashes already adds nothing, so a job whose
//! loads all sit inside its inputs hashes as before.
//!
//! Only the scripts a step runs and the files the inputs name one by one are read, and then what
//! they load, however deep (`beyond.rs`): not every file under a glob. A load that climbs out of
//! the project with `..` counts when it's still inside the repository, as a link's target does.

use super::super::job::DerivedFile;
use super::JobHasher;
use crate::inputs::loaded::{Loads, join, language, loads, may_load, parent};
use anyhow::Result;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

/// The largest file read for its loads: a script is far smaller, and an extensionless file
/// past this (a binary) isn't one.
const MAX_SCANNED: u64 = 1 << 20;

/// What each file loads, by the directory of the script whose run reached it (`$0`): held for
/// the run, since the jobs of one workflow share their scripts.
#[derive(Default)]
pub(super) struct Scans {
    files: BTreeMap<(String, Option<String>), Loads>,
}

/// What a job's scripts load.
pub(super) struct Loaded {
    /// Each file, with the file that loads it
    pub files: Vec<DerivedFile>,
    /// Why the hash is a value used once: a load cigen can't work out the path of
    pub unresolved: Vec<String>,
}

impl JobHasher<'_, '_> {
    /// Hashes into `hasher` the files that `roots` load, however deep, that aren't in `hashed`
    /// already, and lists each with the file that loads it. A path from the working directory
    /// also counts from each of `working_dirs`, the job's own.
    pub(super) fn loaded(
        &mut self,
        roots: &BTreeSet<String>,
        hashed: &BTreeSet<String>,
        working_dirs: &BTreeSet<String>,
        hasher: &mut Sha256,
    ) -> Result<Loaded> {
        let base_dir = self.base_dir;
        let sources: Vec<&String> = roots.iter().filter(|path| may_load(path)).collect();
        let unread: Vec<PathBuf> = sources
            .iter()
            .filter(|path| !self.loads.files.contains_key(&((**path).clone(), None)))
            .map(PathBuf::from)
            .collect();
        crate::tree::prefetch(base_dir, &unread)?;
        let mut found: BTreeMap<String, String> = BTreeMap::new();
        let mut unresolved = BTreeSet::new();
        // Each file with the directory of the script it was reached from, when that differs.
        let mut queue: Vec<(String, Option<String>)> =
            sources.iter().map(|path| ((*path).clone(), None)).collect();
        let mut scanned: BTreeSet<(String, Option<String>)> = queue.iter().cloned().collect();
        while let Some((source, entry)) = queue.pop() {
            let scan = self.scan_loads(&source, entry.as_deref())?;
            unresolved.extend(scan.unresolved);
            // A path from the working directory, from each of the job's own working directories.
            let from_working_dirs = scan
                .cwd
                .iter()
                .flat_map(|path| working_dirs.iter().filter_map(move |dir| join(dir, path)));
            let candidates: BTreeSet<String> = scan
                .paths
                .iter()
                .cloned()
                .chain(from_working_dirs)
                .collect();
            for path in candidates {
                let known = hashed.contains(&path) || found.contains_key(&path);
                if !known && !self.loadable(&path)? {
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
        let paths: Vec<PathBuf> = found
            .keys()
            .filter(|path| !path.starts_with("../"))
            .map(PathBuf::from)
            .collect();
        self.files.prepare(base_dir, &paths)?;
        let mut files = Vec::new();
        for (path, source) in found {
            let digest = self
                .files
                .hash_file(&base_dir.join(&path), Path::new(&path))?;
            hasher.update(b"\0loaded\0");
            hasher.update(path.as_bytes());
            hasher.update([0u8]);
            hasher.update(&digest);
            files.push(DerivedFile {
                path,
                reason: "loaded",
                by: Some(source),
            });
        }
        Ok(Loaded {
            files,
            unresolved: unresolved.into_iter().collect(),
        })
    }

    /// Whether `path` is a file CI's checkout has, in the repository, reached through no loop of
    /// links.
    fn loadable(&self, path: &str) -> Result<bool> {
        if path.starts_with("../") && !self.in_repository(path) {
            return Ok(false);
        }
        if self.link_target(path).is_none() {
            return Ok(false);
        }
        crate::tree::is_file(self.base_dir, Path::new(path))
    }

    /// Whether `path`, which climbs out of the project, is still inside its repository.
    fn in_repository(&self, path: &str) -> bool {
        let Ok(base) = std::fs::canonicalize(self.base_dir) else {
            return false;
        };
        let Ok(Some(top)) = crate::tree::repository_top(&base) else {
            return false;
        };
        let mut at = base;
        for part in Path::new(path).components() {
            match part {
                Component::ParentDir => {
                    if !at.pop() {
                        return false;
                    }
                }
                Component::Normal(part) => at.push(part),
                _ => {}
            }
        }
        at.starts_with(&top) && at != top
    }

    /// What `source` loads, reached from a script in `entry`: read once per run.
    fn scan_loads(&mut self, source: &str, entry: Option<&str>) -> Result<Loads> {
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
                    None => Loads::default(),
                }
            }
            None => Loads::default(),
        };
        self.loads.files.insert(key, found.clone());
        Ok(found)
    }

    /// The path `path` leads to, following links (their text, which hashing has fetched already,
    /// never a blob): `path` itself when it isn't a link, `None` when a link leaves the
    /// repository, goes round in a loop or can't be read.
    fn link_target(&self, path: &str) -> Option<String> {
        let mut path = path.to_string();
        for _ in 0..crate::tree::MAX_LINKS {
            if !crate::tree::is_link(self.base_dir, Path::new(&path)).ok()? {
                return Some(path);
            }
            let text = crate::tree::link_text(self.base_dir, Path::new(&path)).ok()??;
            path = join(parent(&path), text.to_str()?)?;
            if path.starts_with("../") && !self.in_repository(&path) {
                return None;
            }
        }
        None
    }
}
