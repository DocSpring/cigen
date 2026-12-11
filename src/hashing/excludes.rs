//! Warnings about input excludes (#346), from what each job with one hashes: an exclude that
//! covers a file the job derives (it stays an input), one that removes nothing, and an input an
//! exclude leaves with no files. `validate` lists them and `generate` prints them.
use super::floating::{ReplayChannels, Source, with_source};
use super::{FileHasher, JobHash, PipelineValues, hash_job};
use crate::schema::CigenConfig;
use anyhow::{Context, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::rc::Rc;

/// The warnings' code, stable for `--format json`.
pub const CODE: &str = "input_exclude";

/// Each warning about the config's excludes, in job order.
pub fn warnings(config: &CigenConfig, root: &Path) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let source = Source::Fixed {
        channels: Rc::new(ReplayChannels::default()),
    };
    with_source(source, || -> Result<()> {
        let mut files = FileHasher::new(None);
        for (job_id, job) in &config.jobs {
            if !has_excludes(config, &job.inputs) {
                continue;
            }
            // A matrix job's entries share their inputs: its first entry stands for them.
            let entry = match job.matrix {
                Some(_) => crate::orchestrator::job_instances(config, job_id)?
                    .first()
                    .map(|instance| serde_json::to_string(&instance.matrix_values))
                    .transpose()?,
                None => None,
            };
            let pipeline = PipelineValues::default();
            let hashed = hash_job(
                config,
                job_id,
                root,
                &mut files,
                None,
                None,
                entry.as_deref(),
                &pipeline,
            )
            .with_context(|| format!("hashing job `{job_id}`"))?;
            out.extend(job_warnings(job_id, &hashed));
        }
        Ok(())
    })?;
    Ok(out)
}

/// Whether the job's inputs, or a group they use, have an exclude.
fn has_excludes(config: &CigenConfig, inputs: &crate::schema::InputList) -> bool {
    !inputs.exclude.is_empty()
        || inputs
            .include
            .iter()
            .filter_map(|e| e.strip_prefix('@'))
            .any(|group| {
                config
                    .input_group_globs(group)
                    .is_ok_and(|globs| globs.iter().any(|glob| !glob.excludes.is_empty()))
            })
}

fn job_warnings(job_id: &str, job: &JobHash) -> Vec<String> {
    let mut out = Vec::new();
    // Each exclude (where it's written, its glob) and every file it removed in this job.
    let mut removed: BTreeMap<(&str, &str), BTreeSet<&str>> = BTreeMap::new();
    // The files each exclude was matched against and kept: where a case-only match shows.
    let mut kept: BTreeMap<(&str, &str), BTreeSet<&str>> = BTreeMap::new();
    for input in &job.inputs {
        let mut left = 0;
        let mut took = 0;
        for pattern in &input.patterns {
            left += pattern.files.len() + pattern.submodules.len();
            for exclude in &pattern.excluded {
                took += exclude.files.len();
                removed
                    .entry((exclude.from.as_str(), exclude.pattern.as_str()))
                    .or_default()
                    .extend(exclude.files.iter().map(String::as_str));
                kept.entry((exclude.from.as_str(), exclude.pattern.as_str()))
                    .or_default()
                    .extend(pattern.files.iter().map(String::as_str));
            }
        }
        if left == 0 && took > 0 {
            out.push(format!(
                "job `{job_id}`: excludes remove every file `{}` matches, so it hashes nothing; \
                 narrow the excludes, or remove the input",
                input.entry
            ));
        }
    }
    for ((from, pattern), files) in &removed {
        if !files.is_empty() {
            continue;
        }
        let other_case = case_only(pattern, kept.get(&(*from, *pattern)));
        out.push(match other_case.as_slice() {
            [] => format!(
                "job `{job_id}`: exclude `{pattern}` (in {from}) removes nothing from what the \
                 inputs match: a typo or a stale path? An exclude matches each file by its own \
                 path, not by a path through a symbolic link"
            ),
            [first, ..] => format!(
                "job `{job_id}`: exclude `{pattern}` (in {from}) removes nothing, but ignoring \
                 case it matches `{first}`{more}: globs are case-sensitive, so spell it as git does",
                more = match other_case.len() {
                    1 => String::new(),
                    n => format!(" and {} more", n - 1),
                }
            ),
        });
    }
    let derived = job
        .derived
        .files
        .iter()
        .map(|file| (file.path.as_str(), file.reason.to_string()))
        .chain(job.derived.patterns.iter().flat_map(|pattern| {
            let why = match pattern.modules.as_slice() {
                [] => pattern.reason.to_string(),
                names => format!("module {} adds it", names.join(", ")),
            };
            pattern
                .files
                .iter()
                .map(move |file| (file.as_str(), why.clone()))
        }));
    // The files each set of excludes covers, for one reason, warned once with the first few
    // named: a workspace's every `package.json` under one exclude is one line, not hundreds.
    let mut warned = BTreeSet::new();
    let mut grouped: BTreeMap<(Vec<String>, String), Vec<&str>> = BTreeMap::new();
    for (path, why) in derived {
        // Every exclude that covers the file, not just the first.
        let covering: Vec<String> = removed
            .iter()
            .filter(|(_, files)| files.contains(path))
            .map(|((from, pattern), _)| format!("`{pattern}` (in {from})"))
            .collect();
        if covering.is_empty() || !warned.insert(path) {
            continue;
        }
        grouped.entry((covering, why)).or_default().push(path);
    }
    for ((covering, why), paths) in grouped {
        let (excludes, cover, them) = match covering.len() {
            1 => ("exclude", "covers", "the exclude"),
            _ => ("excludes", "cover", "the excludes"),
        };
        let (files, stay) = match paths.as_slice() {
            [one] => (format!("`{one}`"), "it stays an input"),
            [first, second, third] => (
                format!("`{first}`, `{second}` and `{third}`"),
                "they stay inputs",
            ),
            [first, second] => (format!("`{first}` and `{second}`"), "they stay inputs"),
            [first, second, rest @ ..] => (
                format!("`{first}`, `{second}` and {} more", rest.len()),
                "they stay inputs",
            ),
            [] => continue,
        };
        out.push(format!(
            "job `{job_id}`: {excludes} {} {cover} {files}, which the job derives ({why}), so \
             {stay}; narrow {them} to say so",
            covering.join(" and ")
        ));
    }
    out
}

/// The files of `kept` that `pattern` matches only when case is ignored, sorted.
fn case_only<'a>(pattern: &str, kept: Option<&BTreeSet<&'a str>>) -> Vec<&'a str> {
    let (Some(kept), Ok(matcher)) = (kept, crate::pathspec::matcher_ignoring_case(pattern)) else {
        return Vec::new();
    };
    kept.iter()
        .copied()
        .filter(|file| matcher.is_match(file))
        .collect()
}
