//! Warnings about a template's input exclude that removes files the job's own include names
//! (#449, after #451): a job that extends a template with `exclude: ['**/*.md']` and lists
//! `docs/**` itself loses its docs from its hash without saying so, and skips when only they
//! change. `validate` lists them.

use crate::pathspec;
use crate::schema::CigenConfig;
use crate::schema::added_by;
use std::collections::BTreeSet;
use std::path::Path;

/// The warnings' code, stable for `--format json`.
pub const CODE: &str = "template_exclude_removes_job_input";

/// Each warning, in job order, then the template's exclude order.
pub fn warnings(config: &CigenConfig, root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for (job_id, job) in &config.jobs {
        let excludes: Vec<_> = job
            .template_origins
            .iter()
            .filter(|origin| origin.key == "inputs.exclude")
            .filter_map(|origin| {
                let pattern: String = serde_json::from_str(&origin.value).ok()?;
                let template = origin.from.strip_prefix("template ")?;
                Some((template, pattern))
            })
            .collect();
        if excludes.is_empty() {
            continue;
        }
        // The job's own includes, groups expanded, and the files each matches.
        let own: Vec<(String, BTreeSet<String>)> = job
            .inputs
            .include
            .iter()
            .filter(|item| added_by(&job.template_origins, "inputs", item).is_none())
            .flat_map(|item| match item.strip_prefix('@') {
                Some(group) => config.input_group_patterns(group).unwrap_or_default(),
                None => vec![item.clone()],
            })
            .map(|pattern| {
                let files = pathspec::list_inputs(root, &pattern)
                    .unwrap_or_default()
                    .iter()
                    .map(|file| pathspec::slash(file))
                    .collect();
                (pattern, files)
            })
            .collect();
        for (template, pattern) in excludes {
            let removed: BTreeSet<String> = pathspec::list_files(root, &pattern)
                .unwrap_or_default()
                .iter()
                .map(|file| pathspec::slash(file))
                .collect();
            let hit = own.iter().find_map(|(include, files)| {
                let lost: Vec<&String> = files.intersection(&removed).collect();
                lost.first().map(|first| (include, *first, lost.len()))
            });
            if let Some((include, file, count)) = hit {
                let more = match count {
                    1 => String::new(),
                    n => format!(" and {} more", n - 1),
                };
                out.push(format!(
                    "job `{job_id}`: template `{template}`'s exclude `{pattern}` removes \
                     `{file}`{more}, which the job's own input `{include}` names, so the job \
                     doesn't hash it; narrow the exclude, or move it into the jobs that want it"
                ));
            }
        }
    }
    out
}
