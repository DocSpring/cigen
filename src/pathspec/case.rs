//! Input globs are case-sensitive on every OS, as git is, so every runner lists the same files.
//! But Windows and macOS open `README.MD` when git has `README.md`: an input in the build's
//! spelling would match nothing while the build reads the file, a false skip (#301). So a job's
//! glob that matches nothing as written, but matches files in another case that none of the
//! job's other globs hash, is refused, naming git's spelling. A submodule counts as a file here,
//! by its path. Files that differ only in case, and globs that match more files ignoring case
//! than as written, get a warning at generate time.
//!
//! Case is compared in ASCII only, as git's `icase` pathspecs and globset do: `É.md` and `é.md`
//! are different names here.

mod empty;
mod matching;

use super::disk::matcher;
use super::{gitlinks, globs, slash};
use anyhow::{Context, Result, bail};
use matching::{Entry, Icase};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Refuses `pattern`, which matches no files as written, when it matches `spellings` (sorted,
/// `/`-separated) ignoring case.
fn refuse(pattern: &str, spellings: &[&String]) -> Result<()> {
    let Some(first) = spellings.first() else {
        return Ok(());
    };
    let named = match spellings.len() {
        1 => format!("`{first}`"),
        2 => format!("`{first}` and `{}`", spellings[1]),
        n => format!("`{first}`, `{}` and {} more", spellings[1], n - 2),
    };
    bail!(
        "`{pattern}` matches no files, but ignoring case it matches {named}: inputs are \
         case-sensitive, on Windows and macOS too, so spell it as git does"
    )
}

/// Every file of a project (tracked files and submodules in a git repository; outside one, the
/// files on disk that its `.gitignore` files don't ignore), read once, to check many patterns.
pub struct CaseCheck {
    files: Vec<String>,
    links: Vec<String>,
    cache: matching::Cache,
    /// Outside git, every file on disk, ignored ones included, as hashing reads them: what the
    /// refusal checks, so an input can't miss a file hashing would have read. `None` in git.
    on_disk: Option<(Vec<String>, matching::Cache)>,
}

impl CaseCheck {
    pub fn new(base_dir: &Path) -> Result<Self> {
        let links: Vec<String> = gitlinks::pins(base_dir)?
            .keys()
            .map(|link| slash(link))
            .collect();
        // A name that isn't UTF-8 matches no pattern, so it's left out here; hashing a job
        // whose inputs reach it fails on it.
        let (files, on_disk) = match super::tracked_names(base_dir, "**", &globs("**")?, false)? {
            Some(names) => (
                names
                    .into_iter()
                    .filter_map(|name| String::from_utf8(name).ok())
                    .map(PathBuf::from)
                    .collect(),
                None,
            ),
            None => {
                let every = super::files_under(base_dir, Path::new(""))?;
                let every = every
                    .iter()
                    .filter_map(|f| f.to_str())
                    .map(|f| slash(Path::new(f)));
                (
                    unignored_files(base_dir)?,
                    Some((every.collect(), matching::Cache::default())),
                )
            }
        };
        Ok(Self {
            files: files.iter().map(|file| slash(file)).collect(),
            links,
            cache: matching::Cache::default(),
            on_disk,
        })
    }

    /// The project's files as they are now, listed afresh and shared with later `shared` calls
    /// for the same directory. Loading the config calls this, so each load (each commit
    /// `cigen replay` checks out in one worktree) sees its own tree, and generating after the
    /// load reuses the listing.
    /// Inside a [`super::Snapshot`] the listing is the snapshot's, which hashing uses too.
    pub fn relist(base_dir: &Path) -> Result<Arc<Self>> {
        let check = Self::current(base_dir)?;
        Self::cache().insert(base_dir.to_path_buf(), check.clone());
        Ok(check)
    }

    /// The project's files for hashing to check: the snapshot's when one is open, else listed
    /// now.
    pub fn current(base_dir: &Path) -> Result<Arc<Self>> {
        super::snapshot::case_check(base_dir, || Self::new(base_dir))
    }

    /// The listing the last load of `base_dir` made, or a new one.
    pub fn shared(base_dir: &Path) -> Result<Arc<Self>> {
        if let Some(check) = Self::cache().get(base_dir) {
            return Ok(check.clone());
        }
        Self::relist(base_dir)
    }

    fn cache() -> std::sync::MutexGuard<'static, BTreeMap<PathBuf, Arc<CaseCheck>>> {
        static SHARED: Mutex<BTreeMap<PathBuf, Arc<CaseCheck>>> = Mutex::new(BTreeMap::new());
        SHARED.lock().expect("the shared case check lock")
    }

    /// Matches every one of `patterns` now, in one pass, so the per-job checks that follow
    /// find them done.
    pub fn prime<S: AsRef<str>>(&self, patterns: &[S], warnings: bool) {
        let patterns: Vec<&str> = patterns.iter().map(AsRef::as_ref).collect();
        let (files, cache) = self.refusal_list();
        cache.matched(files, &self.links, &patterns, Icase::Unmatched);
        if warnings {
            self.cache
                .matched(&self.files, &self.links, &patterns, Icase::All);
        }
    }

    /// The listing the refusal checks: every file hashing could read.
    fn refusal_list(&self) -> (&[String], &matching::Cache) {
        match &self.on_disk {
            Some((files, cache)) => (files, cache),
            None => (&self.files, &self.cache),
        }
    }

    /// Refuses each of one job's `patterns` that matches nothing as written but matches files
    /// ignoring case that none of the job's patterns hash, all of them in one error.
    /// `['readme.md', 'README.md']` passes: the second hashes what the first would miss.
    pub fn check<S: AsRef<str>>(&self, patterns: &[S]) -> Result<()> {
        let refused = self.refusals(patterns);
        if !refused.is_empty() {
            bail!("{}", refused.join("\n"));
        }
        Ok(())
    }

    /// Each refusal `check` makes, one per pattern however often the job lists it, in order.
    pub fn refusals<S: AsRef<str>>(&self, patterns: &[S]) -> Vec<String> {
        let mut seen = BTreeSet::new();
        let names: Vec<&str> = patterns
            .iter()
            .map(AsRef::as_ref)
            .filter(|pattern| seen.insert(*pattern))
            .collect();
        let (files, cache) = self.refusal_list();
        let matched = cache.matched(files, &self.links, &names, Icase::Unmatched);
        let hashed: BTreeSet<&String> = matched
            .iter()
            .filter_map(Entry::matched)
            .flat_map(|m| m.exact.iter())
            .collect();
        let mut refused = Vec::new();
        for (pattern, found) in names.iter().zip(&matched) {
            let found = match found {
                Entry::Matched(found) => found,
                Entry::Invalid => continue,
                Entry::TooBig => {
                    refused.push(format!(
                        "{} is too big for cigen to check its letter case (globset's size \
                         limit), so it can't be hashed safely: split it into smaller globs",
                        quoted(pattern)
                    ));
                    continue;
                }
            };
            if !found.exact.is_empty() {
                continue;
            }
            let icase = found.icase.as_deref().into_iter().flatten();
            let missed: Vec<&String> = icase.filter(|file| !hashed.contains(file)).collect();
            if let Err(error) = refuse(pattern, &missed) {
                refused.push(error.to_string());
            }
        }
        refused
    }

    /// Each of one job's `patterns` that matches some files as written and others only ignoring
    /// case, which no pattern of the job hashes: on Windows or macOS those are the same
    /// directory or file, so a change to them would skip the job. With the files it misses.
    pub fn partial<S: AsRef<str>>(&self, patterns: &[S]) -> Vec<(String, Vec<String>)> {
        let names: Vec<&str> = patterns.iter().map(AsRef::as_ref).collect();
        let matched = self
            .cache
            .matched(&self.files, &self.links, &names, Icase::All);
        let hashed: BTreeSet<&String> = matched
            .iter()
            .filter_map(Entry::matched)
            .flat_map(|m| m.exact.iter())
            .collect();
        names
            .iter()
            .zip(&matched)
            .filter_map(|(pattern, found)| {
                let found = found.matched().filter(|found| !found.exact.is_empty())?;
                let icase = found.icase.as_deref().into_iter().flatten();
                let missed: Vec<String> = icase
                    .filter(|file| !hashed.contains(file))
                    .cloned()
                    .collect();
                (!missed.is_empty()).then(|| (pattern.to_string(), missed))
            })
            .collect()
    }

    /// Each set of files that differ only in case (sorted) where one of them matches one of
    /// `patterns` as written.
    pub fn collisions<'a>(&self, patterns: impl IntoIterator<Item = &'a str>) -> Vec<Vec<String>> {
        let mut by_case: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for file in &self.files {
            by_case
                .entry(file.to_ascii_lowercase())
                .or_default()
                .push(file.clone());
        }
        let matchers: Vec<_> = patterns
            .into_iter()
            .filter_map(|pattern| matcher(pattern, &globs(pattern).ok()?, false).ok())
            .collect();
        by_case
            .into_values()
            .filter(|files| files.len() > 1)
            .filter(|files| {
                files
                    .iter()
                    .any(|file| matchers.iter().any(|set| set.is_match(file)))
            })
            .map(|mut files| {
                files.sort();
                files
            })
            .collect()
    }
}

/// The files under `base_dir` that its `.gitignore` files don't ignore, relative and sorted: a
/// project outside git, where `node_modules/` and build output would otherwise count. A link
/// counts as a file and isn't followed, as in `git ls-files`.
fn unignored_files(base_dir: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let walk = ignore::WalkBuilder::new(base_dir)
        .hidden(false)
        .ignore(false)
        .git_global(false)
        .git_exclude(false)
        .require_git(false)
        .filter_entry(|entry| entry.file_name() != ".git")
        .build();
    for entry in walk {
        let entry = entry.with_context(|| format!("listing files under {}", base_dir.display()))?;
        let Some(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_file() || kind.is_symlink() {
            let relative = entry
                .path()
                .strip_prefix(base_dir)
                .expect("the walk yields paths under its root");
            if relative.to_str().is_some() {
                files.push(relative.to_path_buf());
            }
        }
    }
    files.sort();
    Ok(files)
}

/// `pattern` quoted for an error: whole when short, otherwise its start and its length, since a
/// glob too big to build can run to hundreds of kilobytes.
fn quoted(pattern: &str) -> String {
    const SHOWN: usize = 80;
    match pattern.char_indices().nth(SHOWN) {
        None => format!("`{pattern}`"),
        Some((end, _)) => format!("`{}…` ({} bytes)", &pattern[..end], pattern.len()),
    }
}
