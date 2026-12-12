//! The files a job hashes beyond its inputs because other files it hashes reach them: what its
//! Rust sources compile in (#554, `compiled_in.rs`) and what its Ruby and shell scripts load
//! (#631, `loaded.rs`).

use super::super::job::{DeclaredInput, DerivedFile, DerivedPattern};
use super::JobHasher;
use crate::schema::Job;
use anyhow::Result;
use sha2::Sha256;
use std::collections::BTreeSet;

impl JobHasher<'_, '_> {
    /// Hashes into `hasher` the files the job's hashed files reach, and lists each; with the
    /// reasons its hash must be a value used once (a file git can't give, an include that leaves
    /// the project, a load whose path cigen can't work out).
    pub(super) fn beyond_inputs(
        &mut self,
        declared: &[DeclaredInput],
        derived_patterns: &[DerivedPattern],
        derived_files: &[String],
        submodules: &[String],
        job: &Job,
        hasher: &mut Sha256,
    ) -> Result<(Vec<DerivedFile>, Vec<String>)> {
        let mut unreadable = Vec::new();
        let (compiled, more) = self
            .tolerating(|this| this.compiled_in(declared, derived_patterns, derived_files, hasher));
        let compiled = compiled?;
        unreadable.extend(more);
        unreadable.extend(compiled.outside);
        // Every file hashed so far, and the scripts to read for loads: those a step runs, and
        // those the inputs name one by one. A file under a glob is an input already, and so
        // mostly are the files it loads; reading them all would read a project's whole tree.
        let hashed: BTreeSet<String> = declared
            .iter()
            .flat_map(|input| &input.patterns)
            .flat_map(|pattern| &pattern.files)
            .chain(derived_patterns.iter().flat_map(|pattern| &pattern.files))
            .chain(derived_files)
            .chain(compiled.files.iter().map(|file| &file.path))
            .cloned()
            .collect();
        let roots: BTreeSet<String> = declared
            .iter()
            .flat_map(|input| &input.patterns)
            .filter(|pattern| !is_glob(&pattern.pattern) && pattern.files.len() == 1)
            .flat_map(|pattern| &pattern.files)
            .chain(derived_files.iter().filter(|path| {
                DerivedFile::new((*path).clone(), submodules).reason == "named in a step"
            }))
            .cloned()
            .collect();
        let working_dirs = working_directories(job);
        let (loaded, more) =
            self.tolerating(|this| this.loaded(&roots, &hashed, &working_dirs, hasher));
        let loaded = loaded?;
        unreadable.extend(more);
        unreadable.extend(loaded.unresolved);
        Ok((
            compiled.files.into_iter().chain(loaded.files).collect(),
            unreadable,
        ))
    }
}

/// Whether an input pattern is a glob (a literal one may still name a directory).
fn is_glob(pattern: &str) -> bool {
    pattern.contains(['*', '?', '[', '{'])
}

/// The directories, relative to the project root, that the job's steps (or the job, or its
/// provider block) name as a working directory, where written as a plain relative path: a
/// script there may load a path from it. One with a variable or an expression can't be placed.
fn working_directories(job: &Job) -> BTreeSet<String> {
    fn walk(value: &serde_json::Value, found: &mut BTreeSet<String>) {
        match value {
            serde_json::Value::Object(map) => {
                for (key, item) in map {
                    if let ("working-directory" | "working_directory", Some(dir)) =
                        (key.as_str(), item.as_str())
                    {
                        let dir = dir.trim();
                        if !dir.contains(['$', '{', '<', '~', '\\'])
                            && let Some(dir) = crate::inputs::loaded::join("", dir)
                            && !dir.starts_with("..")
                        {
                            found.insert(dir);
                        }
                    }
                    walk(item, found);
                }
            }
            serde_json::Value::Array(items) => items.iter().for_each(|item| walk(item, found)),
            _ => {}
        }
    }
    let mut found = BTreeSet::new();
    if let Ok(value) = serde_json::to_value(job) {
        walk(&value, &mut found);
    }
    found
}
