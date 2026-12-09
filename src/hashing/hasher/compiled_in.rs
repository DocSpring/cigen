//! The files a job's Rust sources compile in from outside what it already hashes (#554):
//! `include_str!("../../docs/schema.md")` in a file the job's inputs list. Each is hashed as a
//! derived input, so an edit to it reruns the job; one outside the project makes the hash a value
//! used once. A file the job hashes already adds nothing, so a job whose includes all sit inside
//! its inputs hashes as before.

use super::super::job::{DeclaredInput, DerivedFile, DerivedPattern};
use super::JobHasher;
use crate::inputs::compiled_in::{Include, includes};
use anyhow::Result;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// What a job's sources compile in from beyond its hashed files.
#[derive(Default)]
pub(super) struct CompiledIn {
    /// Each file, with the source that includes it
    pub files: Vec<DerivedFile>,
    /// Why the hash is a value used once: an include that leaves the project
    pub outside: Vec<String>,
}

/// What each source compiles in (in the crate that compiles it), and where each directory's
/// nearest `Cargo.toml` is: kept for the run, since the jobs of one workflow share their sources.
#[derive(Default)]
pub(super) struct Scans {
    sources: BTreeMap<(String, Option<String>), Vec<Include>>,
    /// The sources read so far, in any crate
    read: BTreeSet<String>,
    manifests: BTreeMap<String, Option<String>>,
}

impl JobHasher<'_, '_> {
    /// Hashes into `hasher` the files the `.rs` files among the job's hashed files compile in
    /// that it doesn't hash already.
    pub(super) fn compiled_in(
        &mut self,
        declared: &[DeclaredInput],
        derived_patterns: &[DerivedPattern],
        derived_files: &[String],
        hasher: &mut Sha256,
    ) -> Result<CompiledIn> {
        let base_dir = self.base_dir;
        let hashed: BTreeSet<&str> = declared
            .iter()
            .flat_map(|input| &input.patterns)
            .flat_map(|pattern| &pattern.files)
            .chain(derived_patterns.iter().flat_map(|pattern| &pattern.files))
            .chain(derived_files)
            .map(String::as_str)
            .collect();
        let sources: Vec<&str> = hashed
            .iter()
            .copied()
            .filter(|path| path.ends_with(".rs"))
            .collect();
        let unread: Vec<PathBuf> = sources
            .iter()
            .filter(|source| !self.scans.read.contains(**source))
            .map(PathBuf::from)
            .collect();
        crate::tree::prefetch(base_dir, &unread)?;
        let mut found: BTreeMap<String, String> = BTreeMap::new();
        let mut out = CompiledIn::default();
        // Each source with its crate's directory (`CARGO_MANIFEST_DIR`). A file compiled in with
        // `include!`, whatever its name, is scanned too, from its own directory but in the crate
        // that includes it (once per crate: a file two crates include may name a file in each),
        // until nothing new turns up. A data include (`include_str!`) is never scanned.
        let mut queue: Vec<(String, Option<String>)> = Vec::new();
        for source in sources {
            let dir = source.rsplit_once('/').map_or("", |(dir, _)| dir);
            queue.push((source.to_string(), self.manifest_dir(dir)?));
        }
        let mut scanned: BTreeSet<(String, Option<String>)> = queue.iter().cloned().collect();
        while let Some((source, crate_dir)) = queue.pop() {
            for include in self.scan(&source, crate_dir.as_deref())? {
                let (path, rust) = match include {
                    Include::Inside(path) => (path, false),
                    Include::Source(path) => (path, true),
                    Include::Outside(path) => {
                        out.outside.push(format!(
                            "`{source}` compiles in `{path}`, outside the project, which cigen can't hash"
                        ));
                        continue;
                    }
                };
                let known = hashed.contains(path.as_str()) || found.contains_key(&path);
                if !known && !crate::tree::is_file(base_dir, Path::new(&path))? {
                    continue;
                }
                if rust && scanned.insert((path.clone(), crate_dir.clone())) {
                    queue.push((path.clone(), crate_dir.clone()));
                }
                if !known {
                    found.insert(path, source.clone());
                }
            }
        }
        let paths: Vec<PathBuf> = found.keys().map(PathBuf::from).collect();
        self.files.prepare(base_dir, &paths)?;
        for (path, source) in found {
            let digest = self
                .files
                .hash_file(&base_dir.join(&path), Path::new(&path))?;
            hasher.update(b"\0compiled-in\0");
            hasher.update(path.as_bytes());
            hasher.update([0u8]);
            hasher.update(&digest);
            out.files.push(DerivedFile {
                path,
                reason: "compiled in",
                by: Some(source),
            });
        }
        Ok(out)
    }

    /// What `source`, compiled in the crate at `crate_dir`, compiles in: read once per run.
    fn scan(&mut self, source: &str, crate_dir: Option<&str>) -> Result<Vec<Include>> {
        let key = (source.to_string(), crate_dir.map(str::to_string));
        if let Some(known) = self.scans.sources.get(&key) {
            return Ok(known.clone());
        }
        let text = crate::tree::read(self.base_dir, Path::new(source))?
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
            .unwrap_or_default();
        let found = if text.contains("include") {
            includes(source, &text, crate_dir)
        } else {
            Vec::new()
        };
        self.scans.read.insert(source.to_string());
        self.scans.sources.insert(key, found.clone());
        Ok(found)
    }

    /// The nearest directory at or above `dir` with a `Cargo.toml`: `CARGO_MANIFEST_DIR`.
    fn manifest_dir(&mut self, dir: &str) -> Result<Option<String>> {
        if let Some(known) = self.scans.manifests.get(dir) {
            return Ok(known.clone());
        }
        let manifest = if dir.is_empty() {
            "Cargo.toml".to_string()
        } else {
            format!("{dir}/Cargo.toml")
        };
        let found = if crate::tree::is_file(self.base_dir, Path::new(&manifest))? {
            Some(dir.to_string())
        } else if dir.is_empty() {
            None
        } else {
            let parent = dir.rsplit_once('/').map_or("", |(parent, _)| parent);
            self.manifest_dir(parent)?
        };
        self.scans.manifests.insert(dir.to_string(), found.clone());
        Ok(found)
    }
}
