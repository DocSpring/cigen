//! The artifacts a job's needed jobs upload (#512, #579). A same-run artifact a job downloads
//! comes from a job whose hash is in this one's only when each name the download may take is one
//! a needed job (or one it needs, and so on) uploads with `actions/upload-artifact`, and no other
//! job may replace it; any other download is a write cigen can't list. Names are compared as
//! literals: an expression is expanded from a literal matrix (`names.rs`), never matched as text,
//! since `build-${{ matrix.os }}` names different artifacts in different jobs.
//!
//! An archive the job then extracts is trusted only when the upload is one archive file
//! (`path: dist/app.tar.gz`): it lands in the download's directory under its own name.
//!
//! An upload by another job that can't replace an artifact (`immutable.rs`: upload-artifact v4
//! and later, never overwriting) counts only against a name a needed job may pass without
//! uploading, or when the downloader's own `if` runs it past a failed need: a needed upload that
//! is itself immutable, runs whenever its job does (no `if:`, no `continue-on-error`) and fails
//! with no files (`if-no-files-found: error`) either made the artifact or failed its job. A local
//! action another job uses is read from the project (`local.rs`); read from
//! the config alone, it's left to the hash, which reads the project.

mod immutable;
mod local;
mod names;
mod outside;

use crate::schema::{CigenConfig, Job};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// What the needed jobs upload, and what other jobs may put in its place.
#[derive(Debug, Default)]
pub struct Uploads {
    /// Per literal name a needed job uploads, the archives it holds by file name: only for an
    /// upload of one archive path with no glob or expression.
    names: BTreeMap<String, BTreeSet<String>>,
    /// Per literal name a needed job uploads, the file name of each upload of one literal path
    /// that doesn't end in `/`. Such a file lands in the download's directory under that name;
    /// a directory's files land there under their own names, which this doesn't list.
    files: BTreeMap<String, BTreeSet<String>>,
    /// The literal names a needed job uploads as one directory (a literal path ending in `/`):
    /// that directory's files land under the download's directory.
    directories: BTreeSet<String>,
    /// Names a job outside the needed ones uploads, lowercased, where that upload may replace an
    /// artifact: any of them may supply a download of the name.
    clobbered: BTreeSet<String>,
    /// Such an upload's name couldn't be expanded: it may be any.
    wild: bool,
    /// Names a job outside the needed ones uploads with an upload that can't replace an
    /// artifact, lowercased: one may supply a download of the name only when no needed upload
    /// of it is certain.
    immutable: BTreeSet<String>,
    /// Such an upload's name couldn't be expanded.
    immutable_wild: bool,
    /// Names, lowercased, that a needed job's upload certainly makes when that job passes.
    certain: BTreeSet<String>,
    /// The combinations of the downloading job's own matrix (`None`: cigen can't know them).
    own: Option<Vec<names::Combination>>,
}

/// The extensions of the archives `tar` and `unzip` read.
const ARCHIVES: &[&str] = &[
    ".tar", ".tar.gz", ".tgz", ".tar.xz", ".txz", ".tar.bz2", ".tbz2", ".tar.zst", ".zip",
];

/// What `job_id`'s needed jobs, direct or not, upload, and what other jobs may replace, with
/// local actions read from the project at `root` (`None`: the config alone, where another job's
/// local action is left to the hash, which reads the project and finds what it uploads).
pub fn needed_uploads(config: &CigenConfig, job_id: &str, root: Option<&Path>) -> Uploads {
    let direct = crate::orchestrator::generated_needs(config).unwrap_or_default();
    let mut needed = BTreeSet::new();
    let mut todo: Vec<&String> = direct.get(job_id).into_iter().flatten().collect();
    while let Some(id) = todo.pop() {
        if needed.insert(id.clone()) {
            todo.extend(direct.get(id).into_iter().flatten());
        }
    }
    let mut uploads = Uploads {
        own: config.jobs.get(job_id).and_then(names::combinations),
        ..Uploads::default()
    };
    // A downloader whose `if` calls `always()`, `failure()` or `cancelled()` may run when a needed
    // upload failed because another job's came first, and then download that one.
    let past_failure = (config.jobs.get(job_id))
        .and_then(|job| job.github.as_ref())
        .and_then(|block| block.get("if"))
        .and_then(serde_yaml::Value::as_str)
        .is_some_and(crate::planning::condition::decides_itself);
    for (id, job) in &config.jobs {
        let mine = needed.contains(id);
        if !mine && id == job_id {
            continue;
        }
        let combinations = names::combinations(job);
        let mut steps = Vec::new();
        upload_steps(config, &job.steps, 0, &mut steps);
        for step in &steps {
            let uses = step.get("uses").and_then(Value::as_str).unwrap_or_default();
            // Inputs cigen can't read (one set in two cases) give no name: a needed job's
            // upload a download can't rely on, and another job's that may be any name.
            let with = crate::action_inputs::json_inputs(step.get("with"));
            let readable = with.is_ok();
            let with = with.unwrap_or_default();
            let input = |key: &str| with.get(key).copied();
            if mine {
                // Only a plain upload-artifact step is a needed upload a download can rely on.
                if outside::upload_action(uses) == Some("artifact") {
                    let name = input("name").and_then(Value::as_str).unwrap_or("artifact");
                    let expanded =
                        (names::expanded(name, combinations.as_deref())).filter(|_| readable);
                    if certain(step) {
                        (uploads.certain)
                            .extend(expanded.iter().flatten().map(|name| name.to_lowercase()));
                    }
                    uploads.add(expanded, input("path").and_then(Value::as_str));
                }
                continue;
            }
            // A local action (the only other kind of step listed): its upload steps, read from
            // the project.
            let foreign = match (uses.trim().starts_with("./"), root) {
                (false, _) => vec![step.clone()],
                (true, None) => continue,
                (true, Some(root)) => {
                    match local::local_uploads(root, &local::in_checkout(uses, job), 0) {
                        Some(found) => found,
                        None => {
                            uploads.wild = true;
                            continue;
                        }
                    }
                }
            };
            for step in &foreign {
                uploads.foreign(step, job, past_failure);
            }
        }
    }
    uploads
}

impl Uploads {
    /// Notes the upload step `step` of `job`, a job the downloader doesn't need.
    fn foreign(&mut self, step: &Map<String, Value>, job: &Job, past_failure: bool) {
        let uses = step.get("uses").and_then(Value::as_str).unwrap_or_default();
        let immutable = !past_failure && immutable::immutable(uses, step.get("with"));
        // Inputs cigen can't read (one set in two cases) may give any name.
        let with = crate::action_inputs::json_inputs(step.get("with"));
        let readable = with.is_ok();
        let with = with.unwrap_or_default();
        // A sub-action whose default cigen doesn't know may upload any name, whatever its inputs
        // say.
        let expanded = match outside::upload_action(uses) {
            Some(default) if !default.is_empty() && readable => {
                let name = (with.get("name").copied())
                    .and_then(Value::as_str)
                    .unwrap_or(default);
                names::outside_expanded(name, job)
            }
            _ => None,
        };
        // A needed job's upload is never certain (an `if:` skips it, a skipped job uploads
        // nothing, `continue-on-error` hides a failure): any other job's upload of the name that
        // may replace an artifact may be the one the download takes. Artifact names compare
        // without case.
        let lowered = expanded.map(|names| names.iter().map(|name| name.to_lowercase()).collect());
        match (lowered, immutable) {
            (Some(names), false) => self.clobbered.extend::<Vec<String>>(names),
            (Some(names), true) => self.immutable.extend::<Vec<String>>(names),
            (None, false) => self.wild = true,
            (None, true) => self.immutable_wild = true,
        }
    }

    /// Notes a needed job's upload of the names `expanded` (none when they can't be expanded:
    /// a download can't rely on it), holding `path`.
    fn add(&mut self, expanded: Option<Vec<String>>, path: Option<&str>) {
        let path = path.unwrap_or_default().trim();
        let one = !path.is_empty() && !path.contains(['\n', '*', '?', '[', '!', '$']);
        let archive = (one && ARCHIVES.iter().any(|extension| path.ends_with(extension)))
            .then(|| path.rsplit('/').next().unwrap_or(path).to_string());
        let file = (one && !path.ends_with('/'))
            .then(|| path.rsplit('/').next().unwrap_or(path))
            .filter(|file| !matches!(*file, "" | "." | ".."))
            .map(str::to_string);
        let directory = one && path.ends_with('/') && !matches!(path, "/" | "./");
        for name in expanded.into_iter().flatten() {
            if directory {
                self.directories.insert(name.clone());
            }
            self.files
                .entry(name.clone())
                .or_default()
                .extend(file.clone());
            let archives = self.names.entry(name).or_default();
            archives.extend(archive.clone());
        }
    }

    /// The literal names a download of `name` takes in each combination of the downloading
    /// job's matrix, if every one is a name a needed job uploads and no other job does: then
    /// only a needed job can supply it, and when none did the download fails.
    pub fn uploaded(&self, name: &str) -> Option<Vec<String>> {
        let expanded = names::expanded(name, self.own.as_deref())?;
        let trusted = !self.wild
            && (expanded.iter()).all(|name| {
                let lowered = name.to_lowercase();
                let replaceable = self.immutable_wild || self.immutable.contains(&lowered);
                self.names.contains_key(name)
                    && !self.clobbered.contains(&lowered)
                    && (!replaceable || self.certain.contains(&lowered))
            });
        trusted.then_some(expanded)
    }

    /// The files a needed job uploads as `name`, each one an upload's only file (`files`).
    pub fn files(&self, name: &str) -> impl Iterator<Item = &String> {
        self.files.get(name).into_iter().flatten()
    }

    /// Whether a needed job uploads `name` as one directory (`directories`).
    pub fn directory(&self, name: &str) -> bool {
        self.directories.contains(name)
    }

    /// The archives a needed job uploads as `name`.
    pub fn archives(&self, name: &str) -> impl Iterator<Item = &String> {
        self.names.get(name).into_iter().flatten()
    }
}

/// Whether the needed upload `step` makes its artifact whenever its job passes: it can't replace
/// one (so it fails if another job's came first), has no `if:` or `continue-on-error`, and fails
/// when it finds no files.
///
/// One way round it is left (#682's review): a needed job that cigen skips in the job
/// (`skip: in_job`) passes having uploaded nothing, and then a download of a fixed name takes
/// another job's upload of it. That needs two jobs uploading one name in a run, which fails the
/// run whenever the needed job doesn't skip, so no real CI has it.
fn certain(step: &Map<String, Value>) -> bool {
    let uses = step.get("uses").and_then(Value::as_str).unwrap_or_default();
    let Ok(with) = crate::action_inputs::json_inputs(step.get("with")) else {
        return false;
    };
    let no_files = (with.get("if-no-files-found").copied())
        .and_then(Value::as_str)
        .map(str::trim);
    immutable::immutable(uses, step.get("with"))
        && step.get("if").is_none_or(Value::is_null)
        && step.get("continue-on-error").is_none_or(Value::is_null)
        && no_files == Some("error")
}

/// The note's code, stable for `--format json`. Updating cigen fixes it, so it doesn't fail
/// `validate --strict`.
pub const UNLISTED_RELEASE_CODE: &str = "upload_artifact_unlisted_release";

/// A note for each job step pinning `actions/upload-artifact` to a commit cigen's table of its
/// v4 and later releases doesn't list (a newer release, say): cigen counts its uploads as ones
/// that may replace another job's artifact, so a job that downloads that artifact may always
/// run, with no other word why.
pub fn unlisted_releases(config: &CigenConfig) -> Vec<String> {
    let mut notes = BTreeSet::new();
    for (id, job) in &config.jobs {
        let mut steps = Vec::new();
        upload_steps(config, &job.steps, 0, &mut steps);
        for step in &steps {
            let uses = step.get("uses").and_then(Value::as_str).unwrap_or_default();
            if let Some(commit) = immutable::unlisted_release(uses) {
                notes.insert(format!(
                    "job `{id}` pins actions/upload-artifact to {commit}, which isn't in cigen's \
                     list of its releases (up to {newest}). cigen reads it as a release before \
                     v4, whose uploads may replace another job's artifact, so a job that \
                     downloads that artifact may always run. Update cigen, or pin a tag (`@v7`).",
                    newest = immutable::NEWEST
                ));
            }
        }
    }
    notes.into_iter().collect()
}

/// The upload steps (and local action steps) in `steps`, and in the commands they use (`- upload_bin`,
/// or with parameters `- upload_bin: { … }`), `depth` commands deep.
fn upload_steps(
    config: &CigenConfig,
    steps: &[crate::schema::Step],
    depth: usize,
    out: &mut Vec<Map<String, Value>>,
) {
    let Ok(Value::Array(steps)) = serde_json::to_value(steps) else {
        return;
    };
    for step in steps {
        let command = match &step {
            Value::String(name) => Some(name.as_str()),
            Value::Object(map) if map.len() == 1 => map.keys().next().map(String::as_str),
            _ => None,
        };
        if let Some(command) = command.and_then(|name| config.commands.get(name)) {
            if depth < 8 {
                upload_steps(config, &command.steps, depth + 1, out);
            }
            continue;
        }
        // An upload action, or a local action, which may run one.
        let upload = (step.get("uses").and_then(Value::as_str)).is_some_and(|uses| {
            outside::upload_action(uses).is_some() || uses.trim().starts_with("./")
        });
        if let Value::Object(map) = step
            && upload
        {
            out.push(map);
        }
    }
}
