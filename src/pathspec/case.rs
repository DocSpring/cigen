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

use super::disk::matcher;
use super::{gitlinks, globs, slash};
use anyhow::{Context, Result, bail};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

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

/// What one pattern matches: as written, and ignoring case.
struct Matched {
    exact: BTreeSet<String>,
    icase: BTreeSet<String>,
}

/// Every file of a project (tracked files and submodules in a git repository; outside one, the
/// files on disk that its `.gitignore` files don't ignore), read once, to check many patterns.
pub struct CaseCheck {
    files: Vec<String>,
    links: Vec<String>,
}

impl CaseCheck {
    pub fn new(base_dir: &Path) -> Result<Self> {
        let links: Vec<String> = gitlinks::pins(base_dir)?
            .keys()
            .map(|link| slash(link))
            .collect();
        // A name that isn't UTF-8 matches no pattern, so it's left out here; hashing a job
        // whose inputs reach it fails on it.
        let files = match super::tracked_names(base_dir, "**", &globs("**")?, false)? {
            Some(names) => names
                .into_iter()
                .filter_map(|name| String::from_utf8(name).ok())
                .map(PathBuf::from)
                .collect(),
            None => unignored_files(base_dir)?,
        };
        Ok(Self {
            files: files.iter().map(|file| slash(file)).collect(),
            links,
        })
    }

    /// What `pattern` matches; `None` when it isn't a valid glob (listing it says why).
    fn matched(&self, pattern: &str) -> Option<Matched> {
        let globs = globs(pattern).ok()?;
        let exact = matcher(pattern, &globs, false).ok()?;
        let icase = matcher(pattern, &globs, true).ok()?;
        let mut found = Matched {
            exact: BTreeSet::new(),
            icase: BTreeSet::new(),
        };
        for file in &self.files {
            if exact.is_match(file) {
                found.exact.insert(file.clone());
            }
            if icase.is_match(file) {
                found.icase.insert(file.clone());
            }
        }
        for link in &self.links {
            if gitlinks::reaches_inside(&globs, link) {
                found.exact.insert(link.clone());
            }
            if gitlinks::reaches_inside_ignoring_case(&globs, link) {
                found.icase.insert(link.clone());
            }
        }
        Some(found)
    }

    /// Refuses the first of one job's `patterns` that matches nothing as written but matches
    /// files ignoring case that none of the job's patterns hash. `['readme.md', 'README.md']`
    /// passes: the second hashes what the first would miss.
    pub fn check<S: AsRef<str>>(&self, patterns: &[S]) -> Result<()> {
        let matched: Vec<(&str, Matched)> = patterns
            .iter()
            .filter_map(|pattern| Some((pattern.as_ref(), self.matched(pattern.as_ref())?)))
            .collect();
        let hashed: BTreeSet<&String> = matched.iter().flat_map(|(_, m)| &m.exact).collect();
        for (pattern, found) in &matched {
            if found.exact.is_empty() {
                let missed: Vec<&String> = found
                    .icase
                    .iter()
                    .filter(|file| !hashed.contains(file))
                    .collect();
                refuse(pattern, &missed)?;
            }
        }
        Ok(())
    }

    /// Each of one job's `patterns` that matches some files as written and others only ignoring
    /// case, which no pattern of the job hashes: on Windows or macOS those are the same
    /// directory or file, so a change to them would skip the job. With the files it misses.
    pub fn partial<S: AsRef<str>>(&self, patterns: &[S]) -> Vec<(String, Vec<String>)> {
        let matched: Vec<(&str, Matched)> = patterns
            .iter()
            .filter_map(|pattern| Some((pattern.as_ref(), self.matched(pattern.as_ref())?)))
            .collect();
        let hashed: BTreeSet<&String> = matched.iter().flat_map(|(_, m)| &m.exact).collect();
        matched
            .iter()
            .filter(|(_, found)| !found.exact.is_empty())
            .filter_map(|(pattern, found)| {
                let missed: Vec<String> = found
                    .icase
                    .iter()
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
