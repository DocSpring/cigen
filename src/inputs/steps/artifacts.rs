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
mod outside;

use crate::schema::CigenConfig;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

/// What the needed jobs upload, and what other jobs may put in its place.
#[derive(Debug, Default)]
pub struct Uploads {
    /// Per literal name a needed job uploads, the archives it holds by file name: only for an
    /// upload of one archive path with no glob or expression.
    names: BTreeMap<String, BTreeSet<String>>,
    /// Names a job outside the needed ones uploads, lowercased: any of them may supply a
    /// download of the name, whatever its version or `overwrite`.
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
                    uploads.add(expanded, input("path").and_then(Value::as_str));
                }
                continue;
            }
            // A local action (the only other kind of step listed) or a sub-action whose default
            // cigen doesn't know may upload any name, whatever its inputs say.
            let expanded = match outside::upload_action(uses) {
                Some(default) if !default.is_empty() && readable => {
                    let name = input("name").and_then(Value::as_str).unwrap_or(default);
                    names::outside_expanded(name, job)
                }
                _ => None,
            };
            // A needed job's upload is never certain (an `if:` skips it, a skipped job uploads
            // nothing, `continue-on-error` hides a failure): any other job's upload of the name,
            // whatever its version or `overwrite`, may be the one the download takes. Artifact
            // names compare without case.
            match expanded {
                Some(expanded) => {
                    (uploads.clobbered).extend(expanded.iter().map(|name| name.to_lowercase()))
                }
                None => uploads.wild = true,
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
    /// job's matrix, if every one is a name a needed job uploads and no other job does: then
    /// only a needed job can supply it, and when none did the download fails.
    pub fn uploaded(&self, name: &str) -> Option<Vec<String>> {
        let expanded = names::expanded(name, self.own.as_deref())?;
        let trusted = !self.wild
            && (expanded.iter()).all(|name| {
                self.names.contains_key(name) && !self.clobbered.contains(&name.to_lowercase())
            });
        trusted.then_some(expanded)
    }

    /// The archives a needed job uploads as `name`.
    pub fn archives(&self, name: &str) -> impl Iterator<Item = &String> {
        self.names.get(name).into_iter().flatten()
    }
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
