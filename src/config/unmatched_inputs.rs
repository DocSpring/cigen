//! Warnings about a job's include input that matches no file (#449). A misspelled path leaves
//! the file the job really reads out of its hash, so a commit that changes only that file skips
//! the job. A literal path that matches nothing is warned about, with a tracked file of the
//! same name when there is one, and a file on disk git doesn't track yet isn't; a glob only
//! when its fixed folder doesn't exist. A glob whose folder exists (`**/*.snap`) may be meant
//! for files added later: it gets a note instead (#519), which `generate` prints too and
//! `validate --strict` doesn't fail on. `validate` lists them all.

use crate::pathspec;
use crate::schema::CigenConfig;
use std::path::Path;

/// The warnings' code, stable for `--format json`.
pub const CODE: &str = "input_matches_nothing";

/// The notes' code (#519): a glob whose folder exists but that matches nothing yet. It may be
/// meant for files added later, so it doesn't fail `validate --strict`.
pub const GLOB_CODE: &str = "input_glob_matches_nothing";

/// What [`check`] found, each in job order, then input order.
#[derive(Debug, Default)]
pub struct Unmatched {
    /// Includes that should match and don't ([`CODE`])
    pub warnings: Vec<String>,
    /// Globs that match nothing yet ([`GLOB_CODE`])
    pub notes: Vec<String>,
}

/// The [`Unmatched::warnings`].
pub fn warnings(config: &CigenConfig, root: &Path) -> Vec<String> {
    check(config, root).warnings
}

/// Every job's include inputs that match nothing. The listing loading the config made finds
/// the few that match nothing as written, in one pass; only those are listed again, with what
/// hashing counts besides (submodules, links on the way), before a warning or a note.
pub fn check(config: &CigenConfig, root: &Path) -> Unmatched {
    let mut inputs = Vec::new();
    for (job_id, job) in &config.jobs {
        for entry in &job.inputs {
            let (patterns, group) = match entry.strip_prefix('@') {
                Some(group) => (
                    config.input_group_patterns(group).unwrap_or_default(),
                    Some(group),
                ),
                None => (vec![entry.clone()], None),
            };
            for pattern in patterns {
                inputs.push((job_id, pattern, group));
            }
        }
    }
    let patterns: Vec<&str> = inputs
        .iter()
        .map(|(_, pattern, _)| pattern.as_str())
        .collect();
    let empty = match pathspec::CaseCheck::shared(root) {
        Ok(listing) => listing.matches_nothing(&patterns),
        Err(_) => vec![true; patterns.len()],
    };
    let mut out = Unmatched::default();
    for ((job_id, pattern, group), empty) in inputs.iter().zip(empty) {
        if !empty {
            continue;
        }
        match unmatched(root, pattern) {
            Some(Kind::Warning(why)) => {
                let group = group.map(|g| format!(" (in @{g})")).unwrap_or_default();
                out.warnings.push(format!(
                    "job `{job_id}` input `{pattern}`{group} matches no file git tracks{why}"
                ));
            }
            Some(Kind::Note) => {
                let group = group.map(|g| format!(", in @{g}")).unwrap_or_default();
                out.notes.push(format!(
                    "`{pattern}` (job `{job_id}`{group}) matches no file git tracks yet; if it \
                     should, check its path and any link on the way"
                ));
            }
            None => {}
        }
    }
    out
}

/// What an include that matches nothing as written comes to.
enum Kind {
    /// A path or a glob that should match: what to add to the warning
    Warning(String),
    /// A glob whose folder exists: it may be meant for files added later
    Note,
}

/// What `pattern`, which matches nothing in the listing, comes to: `None` when hashing still
/// reaches something (a submodule, a link on the way) or it names a file git doesn't track yet
/// but doesn't ignore; a note for a glob whose fixed folder exists (the root always does).
fn unmatched(root: &Path, pattern: &str) -> Option<Kind> {
    // An error (a `\` glob, a leading `!`) is load's to report.
    if !pathspec::list_inputs(root, pattern).ok()?.is_empty() {
        return None;
    }
    let Some(glob) = pattern.find(['*', '?', '[', '{']) else {
        // A file not committed yet is the user's to add, not a typo; an ignored one CI's
        // checkout never has, so it doesn't count.
        if crate::tree::exists(root, Path::new(pattern.trim_start_matches('/'))).unwrap_or(false) {
            return None;
        }
        let name = pattern.rsplit('/').next().unwrap_or(pattern);
        let same_name = pathspec::list_files(root, &format!("**/{name}")).unwrap_or_default();
        return Some(Kind::Warning(match same_name.first() {
            Some(file) => format!(": did you mean `{}`?", pathspec::slash(file)),
            None => String::new(),
        }));
    };
    let Some(folder) = pattern[..glob].rfind('/').map(|end| &pattern[..=end]) else {
        // No fixed folder: the root, which always exists.
        return (!pathspec::matches_untracked(root, pattern)).then_some(Kind::Note);
    };
    let folder = folder.trim_start_matches("./").trim_start_matches('/');
    let there = crate::tree::exists(root, Path::new(folder.trim_end_matches('/'))).unwrap_or(false);
    Some(if there {
        // Files on disk git doesn't track yet are about to be added, as for a path.
        if pathspec::matches_untracked(root, pattern) {
            return None;
        }
        Kind::Note
    } else {
        Kind::Warning(format!(", and there's no folder `{folder}`"))
    })
}
