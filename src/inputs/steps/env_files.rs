//! Files a step runs that write an environment file (`$GITHUB_PATH`) where cigen can't read the
//! write (#523, #529): a file the step names, a file that one names in turn, a task runner's
//! files (`make` a `Makefile`, `npm --prefix sub run` its `package.json`, `rake` its
//! `rakelib`), and a local action's steps, read in order. cigen searches their text
//! (`scan.rs`).

mod bytes;
mod cache;
mod moves;
mod own_dirs;
mod runners;
mod scan;

use super::Walk;
use scan::Scan;
use std::collections::BTreeSet;
use std::path::Path;

impl Walk<'_> {
    /// Notes for later steps that `relative`, a word of a step's `script` placed in the project,
    /// names a file that may write an environment file (#523). One cigen can't read counts as
    /// one that does.
    /// `dirs` are where the step runs: a script it names finds relative names and its task
    /// runners' files there.
    pub(super) fn notes_env_file(
        &self,
        script: bool,
        root: &Path,
        relative: &str,
        dirs: &BTreeSet<String>,
    ) {
        if !script || self.outside_written.borrow().env_file {
            return;
        }
        let mut scan = Scan::new(root, dirs.iter().map(String::as_str));
        let found = scan.file(relative);
        if scan.finish(found) {
            self.wrote_env_file(scan.writer.unwrap_or_else(|| relative.to_string()));
        }
    }

    /// Notes for later steps that a task runner the step's `script` runs (from `start`, the root
    /// or a directory it names) reads a file that may write an environment file (#529).
    pub(super) fn notes_runner_env_file(&self, start: &str, dirs: &BTreeSet<String>, script: &str) {
        let Some(root) = self.root else {
            return;
        };
        if self.outside_written.borrow().env_file {
            return;
        }
        let dirs = dirs.iter().map(String::as_str).chain([start]);
        let mut scan = Scan::new(root, dirs);
        let found = scan.text(start, script, false);
        if scan.finish(found) {
            self.wrote_env_file(
                scan.writer
                    .unwrap_or_else(|| format!("what `{}` runs", script.trim())),
            );
        }
    }

    /// Reads the local action in `relative` step by step, as a job (#529): a step after one
    /// that may write an environment file makes the job unhashable, and one that writes it
    /// changes what the job's later steps run.
    pub(super) fn notes_action_env_file(&mut self, root: &Path, relative: &str) {
        let mut scan = Scan::new(root, [relative]);
        let mut actions = BTreeSet::new();
        let (writes, after) = action_writes(&mut scan, &mut actions, relative);
        if after {
            self.unplaced.insert(format!(
                "a local action (`./{relative}`) whose steps run after one that may write \
                 `$GITHUB_PATH`, `$GITHUB_ENV` or `$BASH_ENV`"
            ));
        }
        if writes {
            self.wrote_env_file(scan.writer.unwrap_or_else(|| format!("./{relative}")));
        }
    }

    /// Notes for later steps that `writer` may write an environment file, and names it in the
    /// warning a later command gets (#658).
    fn wrote_env_file(&self, writer: String) {
        self.outside_written.borrow_mut().env_file = true;
        self.env_writer.borrow_mut().get_or_insert(writer);
    }

    /// Each warning a command gets for running after a step that may write an environment file,
    /// naming the file the walk found (#658).
    pub(super) fn name_env_writer(&mut self) {
        let Some(writer) = self.env_writer.borrow().clone() else {
            return;
        };
        // The entry starts with the reason as the grammar gives it, so its hint is found.
        let generic = format!("{} (`", crate::inputs::paths::after_script_env());
        self.unplaced = std::mem::take(&mut self.unplaced)
            .into_iter()
            .map(|why| match why.starts_with(&generic) {
                true => format!("{why}; one such file is `{writer}`"),
                false => why,
            })
            .collect();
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
