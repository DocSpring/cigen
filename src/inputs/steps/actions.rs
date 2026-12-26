//! Local actions: `uses: ./path` depends on every file in the action's directory.

use super::Walk;
use crate::inputs::paths::project_path;
use anyhow::Result;
use serde_json::{Map, Value};
use std::path::Path;

impl Walk<'_> {
    /// `uses: ./path/to/action` depends on every file in the action's directory.
    pub(super) fn local_action(&mut self, map: &Map<String, Value>) -> Result<()> {
        let Some(root) = self.root else {
            return Ok(());
        };
        let Some(Value::String(uses)) = map.get("uses") else {
            return Ok(());
        };
        let uses = crate::inputs::checkout_path::in_checkout(uses, self.checkout.as_deref());
        let Some(relative) = uses.strip_prefix("./").and_then(project_path) else {
            if uses.starts_with("./") {
                self.note_foreign();
            }
            return Ok(());
        };
        // An action in a submodule counts by its pin, checked out or not. Its steps aren't read,
        // so it may write anywhere outside the project (STATUS 58).
        if let Some(submodule) = self.submodule_holding(&relative) {
            self.files.insert(submodule);
            self.note_foreign();
            return Ok(());
        }
        if !crate::tree::is_dir(root, Path::new(&relative))? {
            return Ok(());
        }
        for path in crate::tree::files_under(root, Path::new(&relative))? {
            self.files.insert(crate::pathspec::slash(&path));
        }
        self.action_runs_written(root, &relative, map)?;
        // Its steps, read as the job's own (#722), before what they leave for later steps: an
        // environment file one writes, or hooks one installs, comes after the steps before it.
        self.action_steps(root, &relative, map)?;
        self.notes_action_env_file(root, &relative);
        self.local_action_hooks(root, &relative)
    }

    /// A local action's `run:` steps after an earlier step may have installed git hooks, if one
    /// runs git, and whether one may install them for later steps (#533).
    fn local_action_hooks(&mut self, root: &Path, relative: &str) -> Result<()> {
        let runs = action_runs(root, relative)?;
        let runs_git = (runs.iter()).any(|run| crate::inputs::paths::text_runs_git(run));
        // Worded as a script's git command is, so it's blamed on the installer (#595).
        let why = crate::inputs::paths::after_hooks(&format!("uses: ./{relative}"));
        if runs_git && self.outside_written.borrow().hooks {
            self.unplaced.insert(why);
        } else if runs_git && self.trusted_left().is_some_and(|left| left.hooks) {
            // Refused but for a trusted step's hooks: that trust is needed (`origins`).
            self.needed_trusted_for(crate::inputs::paths::EarlierStep::Hooks, &why);
        }
        if runs
            .iter()
            .any(|run| crate::inputs::paths::text_installs_hooks(run))
        {
            self.installs_hooks();
        }
        Ok(())
    }

    /// Notes that one of `runs`, the commands of steps the job's modules add, may install git
    /// hooks (#533).
    pub fn modules_ran(&mut self, runs: &[String]) {
        for run in runs {
            self.module_installs(run);
        }
        if runs
            .iter()
            .any(|run| crate::inputs::paths::text_installs_hooks(run))
        {
            self.installs_hooks();
        }
    }

    /// `pnpm/action-setup` with `run_install` (anything but `false`) runs `pnpm install`, whose
    /// scripts may install git hooks (#533).
    pub(super) fn action_installs_hooks(&self, map: &Map<String, Value>) {
        let Some(Value::String(uses)) = map.get("uses") else {
            return;
        };
        if !crate::action_inputs::is_action(uses, "pnpm/action-setup") {
            return;
        }
        // Inputs cigen can't read (one set in two cases) may install too.
        let installs = match crate::action_inputs::json_inputs(map.get("with")) {
            Ok(with) => with.get("run_install").is_some_and(|value| {
                !matches!(value, Value::Bool(false) | Value::Null)
                    && value.as_str() != Some("false")
            }),
            Err(_) => true,
        };
        if installs {
            self.installs_hooks();
        }
    }

    /// A composite action's `run:` steps after earlier steps of the job wrote files (#500): one
    /// that names a file they wrote may run it, and after a write cigen can't name, any may. The
    /// step's `with:` values count as its text too, since a `run:` may use them through
    /// `inputs` (#635's third review).
    fn action_runs_written(
        &mut self,
        root: &Path,
        relative: &str,
        map: &Map<String, Value>,
    ) -> Result<()> {
        // After a script wrote an environment file, any of its steps may run with a `PATH` cigen
        // didn't see (#529).
        let (names, unnamed) = {
            let carried = self.outside_written.borrow();
            (carried.names.clone(), carried.unnamed || carried.env_file)
        };
        if names.is_empty() && !unnamed {
            return Ok(());
        }
        let runs = action_runs(root, relative)?;
        let names_one = |run: &String| {
            run.split(|c: char| c.is_whitespace() || ";&|<>()=:,\"'`$".contains(c))
                .flat_map(|part| part.split('/'))
                .any(|part| names.iter().any(|name| name == part))
        };
        // A folder an earlier step filled under a temporary root, or the root itself (#635's review).
        let folders: Vec<String> = names
            .iter()
            .filter(|name| name.contains('/'))
            .cloned()
            .collect();
        let names_folder =
            |run: &String| crate::inputs::paths::folders::names_folder(&folders, run);
        let given: Vec<String> = (map.get("with").and_then(Value::as_object))
            .into_iter()
            .flat_map(|with| with.values())
            .map(|value| match value {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            })
            .collect();
        // One that names a written file or folder runs what cigen never saw: the job runs even
        // with `strict_inputs: false` (#626). After a write cigen can't name, it only may.
        if (runs.iter().chain(&given)).any(|run| names_one(run) || names_folder(run)) {
            (self.unplaced).insert(format!(
                "a local action (`./{relative}`) {RUNS_WRITTEN_ACTION}"
            ));
        } else if unnamed && !runs.is_empty() {
            self.unplaced.insert(format!(
                "a local action (`./{relative}`) whose steps run after an earlier step wrote a file \
                 cigen can't name or changed `PATH` or the environment where cigen can't read it"
            ));
        }
        Ok(())
    }
}

/// What a local action is refused for when its steps may run a file an earlier step wrote.
pub(in crate::inputs) const RUNS_WRITTEN_ACTION: &str =
    "whose steps run a file an earlier step wrote";

/// The `run:` texts of the composite action in `relative`.
fn action_runs(root: &Path, relative: &str) -> Result<Vec<String>> {
    let mut text = None;
    for name in ["action.yml", "action.yaml"] {
        text = crate::tree::read_to_string(root, &Path::new(relative).join(name))?;
        if text.is_some() {
            break;
        }
    }
    let metadata: serde_yaml::Value = text
        .and_then(|text| serde_yaml::from_str(&text).ok())
        .unwrap_or_default();
    Ok(metadata
        .get("runs")
        .and_then(|runs| runs.get("steps"))
        .and_then(serde_yaml::Value::as_sequence)
        .into_iter()
        .flatten()
        .filter_map(|step| step.get("run").and_then(serde_yaml::Value::as_str))
        .map(str::to_string)
        .collect())
}
