//! The artifacts a job's needed jobs upload (#512, #579). A same-run artifact a job downloads
//! comes from a job whose hash is in this one's only when each name the download may take is one
//! a needed job (or one it needs, and so on) uploads with `actions/upload-artifact`, and no other
//! job may replace it; any other download is a write cigen can't list. Names are compared as
//! literals: an expression is expanded from a literal matrix (`names.rs`), never matched as text,
//! since `build-${{ matrix.os }}` names different artifacts in different jobs.
//!
//! An archive the job then extracts is trusted only when the upload is one archive file
//! (`path: dist/app.tar.gz`): it lands in the download's directory under its own name.

mod names;

use crate::schema::CigenConfig;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

/// What the needed jobs upload, and what other jobs may put in its place.
#[derive(Debug, Default)]
pub struct Uploads {
    /// Per literal name a needed job uploads, the archives it holds by file name: only for an
    /// upload of one archive path with no glob or expression.
    names: BTreeMap<String, BTreeSet<String>>,
    /// Names a job outside the needed ones uploads where it may replace an artifact: with
    /// `overwrite`, or an `upload-artifact` before v4, which adds to one of the same name.
    clobbered: BTreeSet<String>,
    /// Such an upload's name couldn't be expanded: it may be any.
    wild: bool,
    /// The combinations of the downloading job's own matrix (`None`: cigen can't know them).
    own: Option<Vec<names::Combination>>,
}

/// The extensions of the archives `tar` and `unzip` read.
const ARCHIVES: &[&str] = &[
    ".tar", ".tar.gz", ".tgz", ".tar.xz", ".txz", ".tar.bz2", ".tbz2", ".tar.zst", ".zip",
];

/// What `job_id`'s needed jobs, direct or not, upload, and what other jobs may replace.
pub fn needed_uploads(config: &CigenConfig, job_id: &str) -> Uploads {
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
    for (id, job) in &config.jobs {
        let mine = needed.contains(id);
        if !mine && id == job_id {
            continue;
        }
        let combinations = names::combinations(job);
        // A job that succeeds whatever its steps do may have failed to upload (a name another
        // job took first answers 409).
        let job_tolerates = (job.github.as_ref())
            .and_then(|block| block.get("continue-on-error"))
            .is_some_and(|value| *value != serde_yaml::Value::Bool(false));
        let mut steps = Vec::new();
        upload_steps(config, &job.steps, 0, &mut steps);
        for step in &steps {
            let with = step.get("with");
            let input = |key: &str| with.and_then(|with| with.get(key));
            // upload-artifact's default name.
            let name = input("name").and_then(Value::as_str).unwrap_or("artifact");
            let expanded = names::expanded(name, combinations.as_deref());
            // A needed job's upload counts only when it runs and its failure fails the job: no
            // `if:`, which may skip it, and no `continue-on-error`, which hides a 409.
            // A step's keys serialize as null when it has none.
            let sure = !job_tolerates
                && step.get("if").is_none_or(Value::is_null)
                && step
                    .get("continue-on-error")
                    .is_none_or(|value| matches!(value, Value::Null | Value::Bool(false)));
            if mine {
                if sure {
                    uploads.add(expanded, input("path").and_then(Value::as_str));
                }
            } else if may_replace(step) {
                match expanded {
                    Some(expanded) => uploads.clobbered.extend(expanded),
                    None => uploads.wild = true,
                }
            }
        }
    }
    uploads
}

impl Uploads {
    /// Notes a needed job's upload of the names `expanded` (none when they can't be expanded:
    /// a download can't rely on it), holding `path`.
    fn add(&mut self, expanded: Option<Vec<String>>, path: Option<&str>) {
        let path = path.unwrap_or_default().trim();
        let one = !path.is_empty() && !path.contains(['\n', '*', '?', '[', '!', '$']);
        let archive = (one && ARCHIVES.iter().any(|extension| path.ends_with(extension)))
            .then(|| path.rsplit('/').next().unwrap_or(path).to_string());
        for name in expanded.into_iter().flatten() {
            let archives = self.names.entry(name).or_default();
            archives.extend(archive.clone());
        }
    }

    /// The literal names a download of `name` takes in each combination of the downloading
    /// job's matrix, if every one is a name a needed job surely uploads and no other job may
    /// replace.
    pub fn uploaded(&self, name: &str) -> Option<Vec<String>> {
        let expanded = names::expanded(name, self.own.as_deref())?;
        let trusted = !self.wild
            && (expanded.iter())
                .all(|name| self.names.contains_key(name) && !self.clobbered.contains(name));
        trusted.then_some(expanded)
    }

    /// The archives a needed job uploads as `name`.
    pub fn archives(&self, name: &str) -> impl Iterator<Item = &String> {
        self.names.get(name).into_iter().flatten()
    }
}

/// Whether an `actions/upload-artifact` step may replace an artifact of the same name, or add
/// to it: `overwrite` set to anything but false, or a version before v4 (or one cigen can't
/// read, a commit or a branch).
fn may_replace(step: &Map<String, Value>) -> bool {
    let overwrite =
        (step.get("with").and_then(|with| with.get("overwrite"))).is_some_and(|value| {
            !matches!(value, Value::Bool(false)) && value.as_str() != Some("false")
        });
    let uses = step.get("uses").and_then(Value::as_str).unwrap_or_default();
    let version = uses
        .split_once('@')
        .map_or("", |(_, version)| version.trim());
    let major = version
        .strip_prefix('v')
        .and_then(|rest| rest.split('.').next())
        .and_then(|major| major.parse::<u32>().ok());
    overwrite || major.is_none_or(|major| major < 4)
}

/// The `actions/upload-artifact` steps in `steps`, and in the commands they use (`- upload_bin`,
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
        let upload = (step.get("uses").and_then(Value::as_str))
            .is_some_and(|uses| uses.trim().split('@').next() == Some("actions/upload-artifact"));
        if let Value::Object(map) = step
            && upload
        {
            out.push(map);
        }
    }
}
