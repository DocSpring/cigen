//! Files a step runs that write an environment file (`$GITHUB_PATH`) where cigen can't read the
//! write (#523, #529): a file the step names, a file that one names in turn, a task runner's
//! files (`make` a `Makefile`, `npm --prefix sub run` its `package.json`, `rake` its
//! `rakelib`), and a local action's steps, read in order. cigen searches their text
//! (`scan.rs`).

mod bytes;
mod cache;
mod make_goals;
mod make_narrow;
mod moves;
mod npm;
mod own_dirs;
mod runners;
mod scan;

use super::Walk;
use scan::Scan;
use std::collections::BTreeSet;
use std::path::Path;

/// The project files `script` names only for reading (#775), as paths from each of `dirs`, and
/// as the files they lead to through links inside the project: the same set for the search
/// of each file the step names (`text/named.rs`) and of the step's own text.
pub(super) fn only_read_paths<'d>(
    root: &Path,
    script: &str,
    dirs: impl Iterator<Item = &'d str> + Clone,
) -> BTreeSet<String> {
    crate::inputs::paths::only_read(script, |word| {
        let paths: Vec<String> = (dirs.clone())
            .flat_map(|dir| crate::inputs::paths::resolve_each(dir, word))
            .collect();
        let real: Vec<String> = (paths.iter())
            .filter_map(|path| crate::inputs::real_path(root, path))
            .collect();
        paths.into_iter().chain(real).collect::<Vec<_>>()
    })
}

/// Variables that change what make reads or runs when the environment sets them, or that
/// this reads as a recipe's shell: every makefile a step reads is then read for every target.
const MAKE_ENV: &[&str] = &[
    "MAKEFLAGS",
    "MFLAGS",
    "GNUMAKEFLAGS",
    "MAKEFILES",
    "SHELL",
    "SHELLFLAGS",
];

/// Whether `value`, a provider block, a job's or a step's `env:`, may set one of [`MAKE_ENV`]:
/// a key with its name anywhere in it, or an `env:` or `environment:` given by an expression.
pub(super) fn sets_make_env(value: &serde_json::Value) -> bool {
    use serde_json::Value;
    match value {
        Value::Object(map) => map.iter().any(|(key, item)| {
            MAKE_ENV.contains(&key.as_str())
                || (matches!(key.as_str(), "env" | "environment")
                    && !matches!(item, Value::Object(_) | Value::Null))
                || sets_make_env(item)
        }),
        Value::Array(items) => items.iter().any(sets_make_env),
        _ => false,
    }
}

/// Whether a step's `script` names one of [`MAKE_ENV`] (`export MAKEFLAGS=-e`), which every
/// `make` it runs, through a script too, inherits.
pub(super) fn script_sets_make_env(script: &str) -> bool {
    MAKE_ENV
        .iter()
        .filter(|name| **name != "SHELL")
        .any(|name| script.contains(name))
}

impl Walk<'_> {
    /// Whether the step being read already names a file that may write an environment file:
    /// searching again finds nothing new. What earlier steps left doesn't stop the search, so
    /// each step that leaves it is named where a later step is refused for it (#595), and a
    /// trusted one, whose flag is dropped, doesn't hide the next (#626).
    pub(super) fn left_env_file(&self) -> bool {
        self.outside_written.borrow().left.env_file
    }

    /// Whether the job's or the step's `env:`, or the step's script, may set a variable that
    /// changes what make reads or runs (`MAKE_ENV`).
    fn make_env(&self) -> bool {
        self.job_make_env || self.step_make_env
    }

    /// Notes that the step being read may write an environment file, for later steps and as
    /// what this step leaves (`Carried::left`), with the files the search went through to find
    /// it (`trail`), which the error names (#658).
    fn wrote_env_file(&self, trail: Option<String>) {
        let mut carried = self.outside_written.borrow_mut();
        carried.env_file = true;
        carried.left.env_file = true;
        if carried.left.env_file_trail.is_none() {
            carried.left.env_file_trail = trail;
        }
    }

    /// Notes for later steps that `relative`, a word of a step's `script` placed in the project,
    /// names a file that may write an environment file (#523). One cigen can't read counts as
    /// one that does.
    /// `dirs` are where the step runs: a script it names finds relative names and its task
    /// runners' files there.
    pub(super) fn notes_env_file(
        &mut self,
        script: bool,
        root: &Path,
        relative: &str,
        dirs: &BTreeSet<String>,
    ) {
        if !script || self.left_env_file() {
            return;
        }
        let mut scan = Scan::new(root, dirs.iter().map(String::as_str))
            .case_sensitive(self.case_sensitive)
            .make_env(self.make_env());
        let found = scan.file(relative);
        // Writes read as the step's own (#586): what reads a value a later step may hold
        // treats it as written here.
        self.env_file_mentioned |= scan.read_own;
        if scan.finish(found) {
            self.wrote_env_file(scan.trail());
        }
    }

    /// Notes for later steps that a task runner the step's `script` runs (from `start`, the root
    /// or a directory it names) reads a file that may write an environment file (#529).
    pub(super) fn notes_runner_env_file(
        &mut self,
        start: &str,
        dirs: &BTreeSet<String>,
        script: &str,
    ) {
        let Some(root) = self.root else {
            return;
        };
        if self.left_env_file() {
            return;
        }
        let only_read =
            only_read_paths(root, script, dirs.iter().map(String::as_str).chain([start]));
        let dirs = dirs.iter().map(String::as_str).chain([start]);
        let mut scan = Scan::new(root, dirs)
            .only_reading(only_read)
            .case_sensitive(self.case_sensitive)
            .make_env(self.make_env());
        let found = scan.text(start, script, false);
        self.env_file_mentioned |= scan.read_own;
        if scan.finish(found) {
            self.wrote_env_file(scan.trail());
        }
    }

    /// Reads the local action in `relative` step by step, as a job (#529): a step after one
    /// that may write an environment file makes the job unhashable, and one that writes it
    /// changes what the job's later steps run.
    pub(super) fn notes_action_env_file(&mut self, root: &Path, relative: &str) {
        let mut scan = Scan::new(root, [relative]).case_sensitive(self.case_sensitive);
        let mut actions = BTreeSet::new();
        let (writes, after) = action_writes(&mut scan, &mut actions, relative);
        if after {
            self.unplaced.insert(format!(
                "a local action (`./{relative}`) whose steps run after one that may write \
                 `$GITHUB_PATH`, `$GITHUB_ENV` or `$BASH_ENV`"
            ));
        }
        if writes {
            let trail = scan
                .trail()
                .unwrap_or_else(|| format!("a step of `./{relative}`"));
            self.wrote_env_file(Some(trail));
        }
    }
}

/// Whether the action in `relative` may write an environment file, and whether one of its
/// steps runs after such a write. Each nested local action (`uses: ./x`) is read in its place.
fn action_writes(scan: &mut Scan, actions: &mut BTreeSet<String>, relative: &str) -> (bool, bool) {
    if !actions.insert(relative.to_string()) {
        return (false, false);
    }
    let mut text = None;
    for name in ["action.yml", "action.yaml"] {
        match crate::tree::read_to_string(scan.root, &Path::new(relative).join(name)) {
            Ok(Some(found)) => {
                text = Some(found);
                break;
            }
            Ok(None) => {}
            Err(_) => return (true, false),
        }
    }
    let Some(text) = text else {
        return (false, false);
    };
    let metadata: serde_yaml::Value = serde_yaml::from_str(&text).unwrap_or_default();
    let steps = (metadata.get("runs").and_then(|runs| runs.get("steps")))
        .and_then(serde_yaml::Value::as_sequence)
        .cloned()
        .unwrap_or_default();
    let (mut wrote, mut after) = (false, false);
    for step in steps {
        after |= wrote;
        if let Some(run) = step.get("run").and_then(serde_yaml::Value::as_str) {
            wrote |= scan::writes(run) || scan.text(relative, run, true);
        }
        let uses = step.get("uses").and_then(serde_yaml::Value::as_str);
        if let Some(nested) = uses.and_then(|uses| uses.strip_prefix("./")) {
            let nested = nested.trim_end_matches('/');
            let (writes, nested_after) = action_writes(scan, actions, nested);
            wrote |= writes;
            after |= nested_after;
        }
    }
    // What else the file names (an input's default, a `with:` value).
    wrote |= scan.text(relative, &text, true);
    (wrote, after)
}
