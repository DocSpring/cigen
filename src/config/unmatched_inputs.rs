//! Warnings about a job's include input that matches no file (#449). A misspelled path leaves
//! the file the job really reads out of its hash, so a commit that changes only that file skips
//! the job. A literal path that matches nothing is warned about, with a tracked file of the
//! same name when there is one, and a file on disk git doesn't track yet isn't; a glob only
//! when its fixed folder doesn't exist, since
//! a glob such as `**/*.snap` may be meant for files added later. `validate` lists them.

use crate::pathspec;
use crate::schema::CigenConfig;
use std::path::Path;

/// The warnings' code, stable for `--format json`.
pub const CODE: &str = "input_matches_nothing";

/// Each warning, in job order, then input order.
pub fn warnings(config: &CigenConfig, root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for (job_id, job) in &config.jobs {
        for entry in &job.inputs {
            let (patterns, group) = match entry.strip_prefix('@') {
                Some(group) => (
                    config.input_group_patterns(group).unwrap_or_default(),
                    format!(" (in @{group})"),
                ),
                None => (vec![entry.clone()], String::new()),
            };
            for pattern in patterns {
                if let Some(why) = unmatched(root, &pattern) {
                    out.push(format!(
                        "job `{job_id}` input `{pattern}`{group} matches no file git tracks{why}"
                    ));
                }
            }
        }
    }
    out
}

/// What to add to the warning when `pattern` matches nothing and should: `None` when it
/// matches a file, names one on disk git doesn't track yet, or is a glob whose fixed folder
/// exists (the root always does).
fn unmatched(root: &Path, pattern: &str) -> Option<String> {
    // An error (a `\` glob, a leading `!`) is load's to report.
    if !pathspec::list_inputs(root, pattern).ok()?.is_empty() {
        return None;
    }
    let Some(glob) = pattern.find(['*', '?', '[']) else {
        // A file not committed yet is the user's to add, not a typo.
        if root.join(pattern.trim_start_matches('/')).exists() {
            return None;
        }
        let name = pattern.rsplit('/').next().unwrap_or(pattern);
        let same_name = pathspec::list_files(root, &format!("**/{name}")).unwrap_or_default();
        return Some(match same_name.first() {
            Some(file) => format!(": did you mean `{}`?", pathspec::slash(file)),
            None => String::new(),
        });
    };
    let folder = pattern[..glob]
        .rfind('/')
        .map(|end| &pattern[..=end])?
        .trim_start_matches("./")
        .trim_start_matches('/');
    (!root.join(folder).exists()).then(|| format!(", and there's no folder `{folder}`"))
}
