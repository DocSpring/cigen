//! Input globs are case-sensitive on every OS, as git is, so every runner lists the same files.
//! But Windows and macOS open `README.MD` when git has `README.md`: an input in the build's
//! spelling would match nothing while the build reads the file, a false skip (#301). So a glob
//! the user wrote that matches nothing, but matches a file in another case, is refused, naming
//! git's spelling. And files that differ only in case get a warning at generate time, since a
//! Windows or macOS checkout keeps only one of them.

use super::disk::{files_under, matcher};
use super::{globs, slash};
use anyhow::{Result, bail};
use std::collections::BTreeMap;
use std::path::Path;

/// Refuses `pattern`, which matches no files as written, when it matches `spellings` (sorted,
/// `/`-separated) ignoring case.
pub(super) fn refuse(pattern: &str, spellings: &[String]) -> Result<()> {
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

/// Every file of a project (tracked files in a git repository, else the files on disk), read
/// once, to check many patterns' case without a `git ls-files` each.
pub struct CaseCheck {
    files: Vec<String>,
}

impl CaseCheck {
    pub fn new(base_dir: &Path) -> Result<Self> {
        let files = files_under(base_dir, Path::new(""))?;
        Ok(Self {
            files: files.iter().map(|file| slash(file)).collect(),
        })
    }

    /// Refuses `pattern` as hashing it would: when it matches no files, but matches some in
    /// another case. A pattern that isn't a valid glob passes here; listing it says why.
    pub fn check(&self, pattern: &str) -> Result<()> {
        let Ok(globs) = globs(pattern) else {
            return Ok(());
        };
        let (Ok(exact), Ok(icase)) = (
            matcher(pattern, &globs, false),
            matcher(pattern, &globs, true),
        ) else {
            return Ok(());
        };
        if self.files.iter().any(|file| exact.is_match(file)) {
            return Ok(());
        }
        let spellings: Vec<String> = self
            .files
            .iter()
            .filter(|file| icase.is_match(file))
            .cloned()
            .collect();
        refuse(pattern, &spellings)
    }

    /// Each set of files that differ only in case (sorted) where one of them matches one of
    /// `patterns` as written.
    pub fn collisions<'a>(&self, patterns: impl IntoIterator<Item = &'a str>) -> Vec<Vec<String>> {
        let mut by_case: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for file in &self.files {
            by_case
                .entry(file.to_lowercase())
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
