//! Directories a step restores from a cache or an artifact into a temporary directory
//! (`actions/cache` with `path: /tmp/d`): their files come from wherever the cache was saved, and
//! cigen never sees them, so a later word under one makes the job always run
//! (`crate::inputs::paths::strict::restored`). An artifact from outside the run, or in a job that
//! needs no other, is a write cigen can't list (`Carried::unnamed`).

use super::Walk;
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
    /// Notes the temporary directories the step `map` restores into, for the steps after it.
    pub(super) fn restored(&self, map: &Map<String, Value>) {
        let Some(Value::String(uses)) = map.get("uses") else {
            return;
        };
        let action = uses.split('@').next().unwrap_or_default();
        // A cache is transparent: its key is the user's to build from what the job reads. An
        // artifact from this run comes from a job this one needs, whose hash is in this one's;
        // one from another run, another repository or a job it doesn't wait for is a write
        // cigen can't list, so a later step may run nothing (#512).
        let with = map.get("with");
        let elsewhere = ELSEWHERE
            .iter()
            .any(|input| with.and_then(|with| with.get(*input)).is_some());
        let third_party =
            action.ends_with("download-artifact") && action != "actions/download-artifact";
        // A name a needed job uploads, downloaded alone: no `pattern:`, which may match any
        // job's, and no missing name, which downloads every artifact of the run.
        let input = |key: &str| with.and_then(|with| with.get(key));
        let name = input("name").and_then(Value::as_str).map(str::trim);
        let same_run = action == "actions/download-artifact"
            && !elsewhere
            && input("pattern").is_none()
            && name.is_some_and(|name| super::artifacts::uploaded(&self.uploads, name));
        if third_party || (action == "actions/download-artifact" && !same_run) {
            self.outside_written.borrow_mut().unnamed = true;
        }
        if let Some(name) = name.filter(|_| same_run) {
            self.same_run_artifact(with, name);
        }
        if !RESTORES.contains(&action) {
            return;
        }
        let Some(Value::String(paths)) = map.get("with").and_then(|with| with.get("path")) else {
            return;
        };
        let mut carried = self.outside_written.borrow_mut();
        for line in paths.lines() {
            let Some(prefix) = super::super::paths::restored_prefix(line) else {
                continue;
            };
            if !carried.restored.contains(&prefix) {
                carried.restored.push(prefix);
            }
        }
    }
}

impl Walk<'_> {
    /// Notes each archive the same-run artifact `name` puts in the project, under the directory
    /// it downloads into (`path: ./`, `dist`; the root when there's none): the file a needed job
    /// uploaded under exactly that name (#512, #579).
    fn same_run_artifact(&self, with: Option<&Value>, name: &str) {
        let Some(archives) = self.uploads.get(name) else {
            return;
        };
        let path = with
            .and_then(|with| with.get("path"))
            .and_then(Value::as_str);
        let path = path.unwrap_or(".").trim();
        let dir = match path {
            "." | "./" | "" => String::new(),
            _ => match crate::inputs::paths::project_path(path.trim_start_matches("./")) {
                Some(dir) => format!("{}/", dir.trim_end_matches('/')),
                None => return,
            },
        };
        let mut carried = self.outside_written.borrow_mut();
        for archive in archives {
            let file = format!("{dir}{archive}");
            if !carried.artifacts.contains(&file) {
                carried.artifacts.push(file);
            }
        }
    }
}
