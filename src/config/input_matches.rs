//! Job input globs that would match the wrong files, refused when the config loads, with the
//! project at hand, so a job can't skip whatever changed:
//!
//! - A glob with a `\` that matches no files: `src\*.rs` or `docs\[guide]` is almost always a
//!   Windows path, and as glob escapes they match nothing (`pathspec::check_matched`).
//! - A glob that matches no files, but matches some in another case that none of the job's
//!   other globs hash: Windows and macOS open `README.MD` when git has `README.md`, so the build
//!   reads a file the job doesn't hash (`pathspec::CaseCheck`, #301). An input group no job uses
//!   is checked alone.
//!
//! Files that differ only in case, and globs that match more files ignoring case than as
//! written, get a warning at generate time.
use super::{ConfigError, ErrorCode};
use crate::pathspec::CaseCheck;
use crate::schema::CigenConfig;
use std::collections::BTreeSet;
use std::path::Path;

/// The warnings' codes, stable for `--format json`.
pub const CASE_COLLISION: &str = "inputs_differ_only_in_case";
pub const CASE_PARTIAL: &str = "input_matches_more_ignoring_case";

/// Where a set of patterns is in the config, and the patterns, groups expanded: each job's
/// inputs, then each input group no job uses.
fn pattern_sets(config: &CigenConfig) -> Vec<(Vec<String>, Vec<String>)> {
    let mut sets = Vec::new();
    let mut used = BTreeSet::new();
    for (id, job) in &config.jobs {
        let workflow = job.workflow.as_deref().unwrap_or_default();
        let mut patterns = Vec::new();
        for entry in &job.inputs {
            match entry.strip_prefix('@') {
                Some(group) => {
                    used.insert(group.to_string());
                    patterns.extend(config.input_group_patterns(group).unwrap_or_default());
                }
                None => patterns.push(entry.clone()),
            }
        }
        if !patterns.is_empty() {
            let at = ["workflows", workflow, "jobs", id, "inputs"];
            sets.push((at.map(String::from).to_vec(), patterns));
        }
    }
    for group in config
        .input_groups
        .keys()
        .filter(|group| !used.contains(*group))
    {
        let patterns = config.input_group_patterns(group).unwrap_or_default();
        // A group another group includes is checked through it.
        let included = config
            .input_groups
            .values()
            .flatten()
            .any(|entry| entry == &format!("@{group}"));
        if !patterns.is_empty() && !included {
            sets.push((vec!["input_groups".to_string(), group.clone()], patterns));
        }
    }
    sets
}

pub(super) fn check(config: &CigenConfig, project_dir: &Path) -> Vec<ConfigError> {
    let sets = pattern_sets(config);
    if sets.is_empty() {
        return Vec::new();
    }
    // Listed afresh for this load (the tree may have changed since the last one), once for every
    // set.
    let case = match CaseCheck::relist(project_dir) {
        Ok(case) => case,
        Err(error) => {
            let message =
                format!("can't list the project's files to check the inputs' case: {error:#}");
            return vec![ConfigError::new(ErrorCode::InvalidInput, message)];
        }
    };
    // Every pattern of every set in one pass, so the checks below find them matched.
    let all: Vec<&String> = sets.iter().flat_map(|(_, patterns)| patterns).collect();
    case.prime(&all, false);
    let mut errors = Vec::new();
    for (path, patterns) in &sets {
        let mut result = Ok(());
        // A `\` that escapes nothing, and braces cigen can't read (#687), fail the listing.
        for pattern in (patterns.iter()).filter(|pattern| pattern.contains(['\\', '{', '}'])) {
            result = result.and(crate::pathspec::list_files(project_dir, pattern).map(drop));
        }
        let at: Vec<&str> = path.iter().map(String::as_str).collect();
        if let Err(error) = result {
            errors.push(ConfigError::new(ErrorCode::InvalidInput, format!("{error:#}")).at(&at));
            continue;
        }
        // Every pattern, escapes included, counts towards what the job hashes, as in `hash`.
        // Each refused glob is a problem of its own.
        for refusal in case.refusals(patterns) {
            errors.push(ConfigError::new(ErrorCode::InvalidInput, refusal).at(&at));
        }
    }
    errors
}

/// Warns about each set of files that differ only in case where a job's input matches one (a
/// Windows or macOS checkout keeps only one of them, so a job there builds a different file
/// than the one git hashed on Linux), and about each job input that matches some files only
/// ignoring case (on Windows or macOS they're the same directory, so a change there skips).
pub fn warn_case_collisions(config: &CigenConfig, project_dir: &Path) {
    let sets = pattern_sets(config);
    if sets.is_empty() {
        return;
    }
    let Ok(case) = CaseCheck::shared(project_dir) else {
        return;
    };
    let every: Vec<&String> = sets.iter().flat_map(|(_, patterns)| patterns).collect();
    case.prime(&every, true);
    let all: BTreeSet<&str> = sets
        .iter()
        .flat_map(|(_, patterns)| patterns)
        .map(String::as_str)
        .collect();
    // Files already named in a collision warning aren't named again as a partial match.
    let mut collided = BTreeSet::new();
    for files in case.collisions(all) {
        collided.extend(files.iter().cloned());
        let named = files
            .iter()
            .map(|file| format!("`{file}`"))
            .collect::<Vec<_>>()
            .join(" and ");
        let message = format!(
            "{named} differ only in case, and a job's inputs match them: a Windows or macOS checkout keeps only one, so a job there may build a different file than the one hashed; rename one"
        );
        crate::report::warn(
            CASE_COLLISION,
            message.clone(),
            format!("warning: {message}"),
        );
    }
    let mut warned = BTreeSet::new();
    for (_, patterns) in &sets {
        for (pattern, missed) in case.partial(patterns) {
            if missed.iter().all(|file| collided.contains(file)) {
                continue;
            }
            if !warned.insert((pattern.clone(), missed.clone())) {
                continue;
            }
            let named = match missed.as_slice() {
                [one] => format!("`{one}`"),
                [first, rest @ ..] => format!("`{first}` and {} more", rest.len()),
                [] => continue,
            };
            let message = format!(
                "`{pattern}` matches {named} only ignoring case, so the job doesn't hash it, though a Windows or macOS build reads it under the same name; add an input in its spelling, or rename it"
            );
            crate::report::warn(CASE_PARTIAL, message.clone(), format!("warning: {message}"));
        }
    }
}
