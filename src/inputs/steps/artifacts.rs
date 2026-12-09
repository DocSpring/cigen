//! The artifacts a job's needed jobs upload (#512, #579). A same-run artifact a job downloads
//! comes from a job whose hash is in this one's only when a needed job (or one it needs, and so
//! on) uploads that name with `actions/upload-artifact`; any other download is a write cigen
//! can't list. An archive the job then extracts is trusted only when the download's name is
//! exactly an upload's and that upload is one archive file (`path: dist/app.tar.gz`): the
//! archive lands in the download's directory under its own name.

use crate::schema::CigenConfig;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// Per artifact name the needed jobs upload (as written, expressions included), the archives
/// it holds by file name: only for an upload of one archive path with no glob or expression.
pub type Uploads = BTreeMap<String, BTreeSet<String>>;

/// The extensions of the archives `tar` and `unzip` read.
const ARCHIVES: &[&str] = &[
    ".tar", ".tar.gz", ".tgz", ".tar.xz", ".txz", ".tar.bz2", ".tbz2", ".tar.zst", ".zip",
];

/// What `job_id`'s needed jobs, direct or not, upload.
pub fn needed_uploads(config: &CigenConfig, job_id: &str) -> Uploads {
    let direct = crate::orchestrator::generated_needs(config).unwrap_or_default();
    let mut needed = BTreeSet::new();
    let mut todo: Vec<&String> = direct.get(job_id).into_iter().flatten().collect();
    while let Some(id) = todo.pop() {
        if needed.insert(id.clone()) {
            todo.extend(direct.get(id).into_iter().flatten());
        }
    }
    let mut uploads = Uploads::new();
    for id in &needed {
        if let Some(job) = config.jobs.get(id) {
            uploads_in(config, &job.steps, 0, &mut uploads);
        }
    }
    uploads
}

/// Notes the uploads in `steps`, and in the commands they use (`- upload_bin`, or with
/// parameters `- upload_bin: { … }`), `depth` commands deep.
fn uploads_in(
    config: &CigenConfig,
    steps: &[crate::schema::Step],
    depth: usize,
    uploads: &mut Uploads,
) {
    let Ok(Value::Array(steps)) = serde_json::to_value(steps) else {
        return;
    };
    for step in &steps {
        let command = match step {
            Value::String(name) => Some(name.as_str()),
            Value::Object(map) if map.len() == 1 => map.keys().next().map(String::as_str),
            _ => None,
        };
        if let Some(command) = command.and_then(|name| config.commands.get(name)) {
            if depth < 8 {
                uploads_in(config, &command.steps, depth + 1, uploads);
            }
            continue;
        }
        let uses = step.get("uses").and_then(Value::as_str).unwrap_or_default();
        if uses.trim().split('@').next() != Some("actions/upload-artifact") {
            continue;
        }
        let with = step.get("with");
        let input = |key: &str| with.and_then(|with| with.get(key)).and_then(Value::as_str);
        // upload-artifact's default name.
        let name = input("name").unwrap_or("artifact").trim();
        let archives = uploads.entry(name.to_string()).or_default();
        let path = input("path").unwrap_or_default().trim();
        let one = !path.is_empty() && !path.contains(['\n', '*', '?', '[', '!', '$']);
        if one && ARCHIVES.iter().any(|extension| path.ends_with(extension)) {
            archives.insert(path.rsplit('/').next().unwrap_or(path).to_string());
        }
    }
}

/// Whether a needed job uploads the artifact `name` downloads: by that exact name, or one built
/// from an expression it fits (`dist-${{ matrix.os }}` for `dist-linux`).
pub fn uploaded(uploads: &Uploads, name: &str) -> bool {
    uploads
        .keys()
        .any(|upload| upload == name || fits(upload, name))
}

/// Whether `name` fits `pattern`, each `${{ … }}` in it standing for any text.
fn fits(pattern: &str, name: &str) -> bool {
    if !pattern.contains("${{") || name.contains("${{") {
        return false;
    }
    let mut parts = Vec::new();
    let mut rest = pattern;
    while let Some(start) = rest.find("${{") {
        parts.push(&rest[..start]);
        let Some(end) = rest[start..].find("}}") else {
            return false;
        };
        rest = &rest[start + end + 2..];
    }
    parts.push(rest);
    let (first, last) = (parts[0], parts[parts.len() - 1]);
    if name.len() < first.len() + last.len() || !name.starts_with(first) || !name.ends_with(last) {
        return false;
    }
    let mut middle = &name[first.len()..name.len() - last.len()];
    for part in &parts[1..parts.len() - 1] {
        let Some(at) = middle.find(part) else {
            return false;
        };
        middle = &middle[at + part.len()..];
    }
    true
}

#[cfg(test)]
mod tests {
    use super::{Uploads, uploaded};

    #[test]
    fn a_name_matches_an_upload_exactly_or_through_its_expressions() {
        let uploads: Uploads = ["dist", "app-${{ matrix.os }}-${{ matrix.arch }}.tar"]
            .into_iter()
            .map(|name| (name.to_string(), Default::default()))
            .collect();
        for (name, expected) in [
            ("dist", true),
            ("dist2", false),
            ("app-linux-x64.tar", true),
            ("app--.tar", true),
            ("app-linux.tar", false),
            ("app-linux-x64.tar.gz", false),
            ("ap.tar", false),
            ("app-${{ inputs.x }}-y.tar", false),
        ] {
            assert_eq!(uploaded(&uploads, name), expected, "{name}");
        }
    }
}
