//! Directories outside the project a step restores from a cache or an artifact into
//! (`actions/cache` with `path: /tmp/d` or `~/.cache/d`): their files come from wherever the
//! cache was saved, and cigen never sees them, so a later word under one makes the job always run
//! (`crate::inputs::paths::strict::restored`). A `path:` line cigen can't place (a variable, an
//! expression, a glob from the root) may restore anywhere (`Walk::note_foreign`, STATUS 58). An artifact from outside the run, or in a job that
//! needs no other, is a write cigen can't list (`Carried::unnamed`).

use super::Walk;
use crate::inputs::paths::Restore;
use serde_json::{Map, Value};

/// The actions that put a cache's or an artifact's files at `with.path`.
const RESTORES: &[&str] = &[
    "actions/cache",
    "actions/cache/restore",
    "actions/download-artifact",
];

/// Inputs that make `actions/download-artifact` download from another run or repository.
const ELSEWHERE: &[&str] = &["run-id", "repository", "github-token"];

impl Walk<'_> {
    /// Notes that the step, `uses: uses`, writes files cigen can't list. It's a writer like any
    /// other: a later step refused for it is blamed on it, where `trust_inputs` can go (#626).
    fn unnamed_writer(&self, uses: &str) {
        let mut carried = self.outside_written.borrow_mut();
        carried.unnamed = true;
        carried.left.unnamed = true;
        let line = format!("uses: {uses}");
        carried.unnamed_line.get_or_insert_with(|| line.clone());
        carried.left.unnamed_line.get_or_insert(line);
    }

    /// Notes the temporary directories the step `map` restores into, for the steps after it.
    pub(super) fn restored(&self, map: &Map<String, Value>) {
        let Some(Value::String(uses)) = map.get("uses") else {
            return;
        };
        let action = crate::action_inputs::action(uses);
        let action = action.as_str();
        // Inputs cigen can't read (one set in two cases) may restore anywhere, from anywhere.
        let Ok(with) = crate::action_inputs::json_inputs(map.get("with")) else {
            self.outside_written.borrow_mut().fetched.clear();
            if RESTORES.contains(&action) {
                self.note_foreign();
            }
            if action.contains("download-artifact") || RESTORES.contains(&action) {
                self.unnamed_writer(uses);
            }
            return;
        };
        // A cache is transparent: its key is the user's to build from what the job reads. An
        // artifact from this run comes from a job this one needs, whose hash is in this one's;
        // one from another run, another repository or a job it doesn't wait for is a write
        // cigen can't list, so a later step may run nothing (#512).
        let elsewhere = ELSEWHERE.iter().any(|input| with.contains_key(*input));
        let third_party =
            action.ends_with("download-artifact") && action != "actions/download-artifact";
        // Names a needed job uploads, downloaded alone: no `pattern:`, which may match any
        // job's, and no missing name, which downloads every artifact of the run. The name is
        // expanded with this job's matrix, each value it may take (#579).
        let input = |key: &str| with.get(key).copied();
        let names = (action == "actions/download-artifact" && !elsewhere)
            .then(|| input("pattern").is_none().then_some(input("name")))
            .flatten()
            .flatten()
            .and_then(Value::as_str)
            .and_then(|name| self.uploads.uploaded(name));
        // Any other action may write into a directory a needed job's artifact went to: a script
        // there is no longer only that job's (#605).
        let covered = names.is_some()
            && self.hosted
            && input("path")
                .and_then(Value::as_str)
                .and_then(fetched_dir)
                .is_some();
        if !covered {
            self.outside_written.borrow_mut().fetched.clear();
        }
        if third_party || (action == "actions/download-artifact" && names.is_none()) {
            self.unnamed_writer(uses);
        }
        for name in names.iter().flatten() {
            self.same_run_artifact(input("path"), name);
        }
        if !RESTORES.contains(&action) {
            return;
        }
        let paths = match input("path") {
            None => return,
            Some(Value::String(paths)) => paths,
            Some(_) => return self.note_foreign(),
        };
        // A needed job's artifact in a directory of its own is that job's (`same_run_artifact`):
        // it restores nothing cigen never saw. A cache before or after it there still does.
        for line in paths.lines().filter(|_| !covered) {
            match super::super::paths::restored_prefix(line) {
                Restore::Inside => {}
                Restore::Outside(prefix) => {
                    let mut carried = self.outside_written.borrow_mut();
                    if !carried.restored.contains(&prefix) {
                        carried.restored.push(prefix);
                    }
                }
                Restore::Unknown => self.note_foreign(),
            }
        }
    }
}

impl Walk<'_> {
    /// Notes each archive the same-run artifact `name` puts in the project, under the directory
    /// it downloads into (`path`: `./`, `dist`; the root when there's none): the file a needed job
    /// uploaded under exactly that name (#512, #579). Notes too the file of each upload of one
    /// literal path, and the directory an upload of one directory lands in, for the scripts a step
    /// runs (`artifact_files`, `artifact_dirs`).
    fn same_run_artifact(&self, path: Option<&Value>, name: &str) {
        let archives: Vec<String> = self.uploads.archives(name).cloned().collect();
        let path = path.and_then(Value::as_str);
        let path = path.unwrap_or(".").trim();
        let dir = match path {
            "." | "./" | "" => String::new(),
            _ => match crate::inputs::paths::project_path(path.trim_start_matches("./")) {
                Some(dir) => format!("{}/", dir.trim_end_matches('/')),
                None => {
                    // A runner that isn't new for each job may hold an earlier job's files there.
                    if let Some(dir) = fetched_dir(path).filter(|_| self.hosted) {
                        let mut carried = self.outside_written.borrow_mut();
                        if !carried.fetched.contains(&dir) {
                            carried.fetched.push(dir);
                        }
                    }
                    return;
                }
            },
        };
        (self.artifact_files.borrow_mut())
            .extend(self.uploads.files(name).map(|file| format!("{dir}{file}")));
        if !dir.is_empty() && self.uploads.directory(name) {
            self.artifact_dirs.borrow_mut().insert(dir.clone());
        }
        let mut carried = self.outside_written.borrow_mut();
        for archive in archives {
            let file = format!("{dir}{archive}");
            if !carried.artifacts.contains(&file) {
                carried.artifacts.push(file);
            }
        }
    }
}

/// The temporary directory a download's `path` names, as a script reaches it (`/tmp/dist/`): a
/// literal directory of its own under `/tmp`, never `/tmp` itself, where other tools write too
/// (#605). The runner's temporary directory is spelled with a variable in a script, which the
/// grammar refuses as a script's path anyway.
fn fetched_dir(path: &str) -> Option<String> {
    let path = path.trim().trim_end_matches('/');
    let (root, rest) = ("/tmp/", path.strip_prefix("/tmp/")?);
    let plain = |part: &str| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "._-+@".contains(c))
    };
    (!rest.is_empty() && rest.split('/').all(plain)).then(|| format!("{root}{rest}/"))
}
