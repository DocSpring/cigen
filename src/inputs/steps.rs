//! Walking a job's steps for the files they name, from every directory each step may start in
//! or move to, and for the directories cigen can't place.
//!
//! Two passes over each script. The first follows its moves in order from where the step
//! starts, as the shell would, subshells, `pushd`, `popd` and `cd -` included: a target it can't
//! place (`$DIR`, a glob, a path that leaves the project) or a move it doesn't model makes the
//! job unplaced, so it always runs. It reads only the config, so `crate::skip_flow` gets the
//! same answer as the hash. Files are looked up from every directory that pass reaches, existing
//! or not (a script may create it), and, over-including on purpose, from each `cd` target from
//! every directory reached so far, keeping only directories that exist, so it stays small.

use super::paths::{Place, Rules, Shell, unquote};
use crate::schema::{CigenConfig, Job};
use anyhow::Result;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// More directory changes than this in one step and cigen stops following them: the job always
/// runs.
const MAX_CDS: usize = 64;

/// Why a job always runs when a path reads differently on Windows and elsewhere.
const BACKSLASH: &str = "a path with a backslash, which separates directories only if the runner is Windows (and cigen can't tell)";

/// The shell assumed when cigen can't tell: no backslash paths, and a failing `cd` may not stop
/// the script.
const BASH_WITHOUT_ERREXIT: Shell = Shell {
    windows: false,
    errexit: false,
    subshell_pipes: false,
};

mod actions;
mod conditional;
mod follow;
mod lines;
mod matrix;
mod parameters;
mod restored;
mod shells;
mod text;
pub(crate) use matrix::values as github_matrix_values;
use shells::{quoted, runner_shell};

pub(super) struct Walk<'a> {
    /// The project, where named files are looked up; None to look only for `unplaced`.
    root: Option<&'a Path>,
    rules: Rules,
    /// The project's submodules, relative to `root`: a path inside one counts the submodule.
    submodules: Vec<String>,
    /// The values each matrix key of the job may take, where cigen knows them all.
    matrix: BTreeMap<String, BTreeSet<String>>,
    /// The values each parameter of the command being read may take, where cigen knows them all.
    parameters: BTreeMap<String, BTreeSet<String>>,
    /// Project files the steps name.
    pub files: BTreeSet<String>,
    /// Globs whose matching tracked files decide what a step does (`compgen -G`), relative to
    /// the root: the job's inputs hash what they match.
    pub patterns: BTreeSet<String>,
    /// What the steps name that cigen can't place: each word quoted in backticks as written,
    /// or a description.
    pub unplaced: BTreeSet<String>,
    /// Files the steps read so far wrote outside the project, by name, which a later step may
    /// not run or point a program at, and the temporary directories a cache or an artifact
    /// restored into, which a later step may not name (`strict_moves_after`).
    outside_written: std::cell::RefCell<super::paths::Carried>,
    /// Whether the job needs another, so a same-run artifact comes from a job it waits for.
    needs: bool,
    /// Variables in `env:` blocks a module of the job resolved and hashes what they name
    /// (`crate::modules::resolved_env`), each with its value trimmed: accepted as set there.
    resolved_env: Vec<(String, String)>,
}

/// Where a step's script may be: `start`, where it starts, `dirs`, every directory it might
/// start in, and `shell`, the shell it runs in (None on a runner whose OS cigen can't tell, such
/// as `runs-on: ${{ matrix.os }}`, with no `shell` to decide).
#[derive(Clone)]
struct Starts {
    start: String,
    dirs: BTreeSet<String>,
    shell: Option<Shell>,
}

impl<'a> Walk<'a> {
    pub fn new(root: Option<&'a Path>) -> Self {
        Self {
            root,
            rules: Rules::default(),
            submodules: Vec::new(),
            matrix: BTreeMap::new(),
            parameters: BTreeMap::new(),
            files: BTreeSet::new(),
            patterns: BTreeSet::new(),
            unplaced: BTreeSet::new(),
            outside_written: Default::default(),
            needs: false,
            resolved_env: Vec::new(),
        }
    }

    /// Counts a path inside one of `submodules` (relative to the root) by that submodule.
    pub fn with_submodules(mut self, submodules: Vec<String>) -> Self {
        self.submodules = submodules;
        self
    }

    /// The submodule `relative` is, or is inside, if any.
    fn submodule_holding(&self, relative: &str) -> Option<String> {
        self.submodules
            .iter()
            .find(|submodule| {
                relative
                    .strip_prefix(submodule.as_str())
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
            })
            .cloned()
    }

    /// The job's steps and those of the `commands` it uses, each starting at the root or a
    /// default working directory (the job's, its workflow's or the top-level `github:` block's).
    pub fn job(
        &mut self,
        config: &CigenConfig,
        job: &Job,
        commands: &BTreeSet<String>,
    ) -> Result<()> {
        let workflow = job
            .workflow
            .as_ref()
            .and_then(|name| config.workflows.get(name));
        if config
            .providers
            .iter()
            .any(|provider| provider == "circleci")
        {
            let working_directory = [job.circleci.as_ref(), config.circleci.as_ref()]
                .into_iter()
                .flatten()
                .find_map(|block| block.get("working_directory")?.as_str())
                .unwrap_or("~/project");
            self.rules = Rules::new(Some(working_directory));
        }
        self.matrix = matrix::values(job.github.as_ref());
        self.needs = !job.needs.is_empty();
        self.resolved_env = (crate::modules::resolved_env(config, job).into_iter())
            .map(|(name, value)| (name.to_string(), value.trim().to_string()))
            .collect();
        let blocks = [
            job.github.as_ref(),
            workflow.and_then(|workflow| workflow.github.as_ref()),
            config.github.as_ref(),
        ];
        self.env_vars(
            job.env
                .iter()
                .map(|(key, value)| (key.as_str(), Some(value.as_str()))),
        );
        for block in blocks.iter().flatten() {
            if let Some(env) = block.get("env").and_then(|env| env.as_mapping()) {
                self.env_vars(
                    env.iter()
                        .filter_map(|(key, value)| Some((key.as_str()?, value.as_str()))),
                );
            }
        }
        // The most specific `defaults.run.shell` decides, else the runner.
        let written = blocks.iter().find_map(|block| {
            (*block)?
                .get("defaults")?
                .get("run")?
                .get("shell")?
                .as_str()
        });
        let shell = match written {
            Some(text) => self.shell(text),
            None => runner_shell(job),
        };
        let mut starts = Starts {
            start: String::new(),
            dirs: BTreeSet::from([String::new()]),
            shell,
        };
        let mut most_specific = None;
        for block in blocks {
            let Some(value) =
                block.and_then(|block| block.get("defaults")?.get("run")?.get("working-directory"))
            else {
                continue;
            };
            let place = match value.as_str() {
                Some(text) => match self.written_directory(text, shell) {
                    Some(place) => place,
                    None => continue,
                },
                None => Place::Unknown,
            };
            if let Place::Inside(dir) = &place {
                starts.dirs.insert(dir.clone());
            }
            if place == Place::Unknown {
                self.unplaced
                    .insert("`defaults.run.working-directory`".to_string());
            }
            most_specific.get_or_insert(place);
        }
        if let Some(Place::Inside(dir)) = most_specific {
            starts.start = dir;
        }
        // Steps a module added are left out: their text is cigen's own, each module checks the
        // parameters it puts into them as plain values (`crate::modules::plain_parameters`),
        // and the module's entry and inputs hash them. Each step runs in a shell of its own,
        // so where they move doesn't carry over.
        let own: Vec<_> = (job.steps.iter().enumerate())
            .filter(|(index, _)| !job.module_steps.contains(index))
            .map(|(_, step)| step)
            .collect();
        let own = serde_json::to_value(own)?;
        self.value(&own, &starts)?;
        // Every step that may call a command: the job's own and the other commands'.
        let mut calls = vec![own];
        for name in commands {
            calls.push(serde_json::to_value(&config.commands[name].steps)?);
        }
        for name in commands {
            let command = &config.commands[name];
            self.parameters = parameters::values(name, command, &calls);
            self.value(&serde_json::to_value(&command.steps)?, &starts)?;
            self.parameters.clear();
            // A parameter's default fills `<< parameters.x >>` when a call leaves it out, so
            // it's read like any other step string (a call's own values are in its step).
            for parameter in command.parameters.values() {
                if let Some(default) = &parameter.default {
                    self.value(&serde_json::to_value(default)?, &starts)?;
                }
            }
        }
        Ok(())
    }

    /// Every file a string in `value` names, from where its step may be.
    fn value(&mut self, value: &Value, starts: &Starts) -> Result<()> {
        match value {
            Value::String(text) => self.text(text, starts, false),
            Value::Array(items) => {
                for item in items {
                    self.value(item, starts)?;
                }
            }
            Value::Object(map) => {
                self.local_action(map)?;
                self.restored(map);
                // A step's own working directory is relative to the workspace (on CircleCI, to
                // the job's working directory), so it starts from the root.
                let mut starts = starts.clone();
                if let Some(Value::Object(env)) = map.get("env") {
                    self.env_vars(
                        env.iter()
                            .map(|(key, value)| (key.as_str(), value.as_str())),
                    );
                }
                if let Some(Value::String(shell)) = map.get("shell") {
                    starts.shell = self.shell(shell);
                }
                for key in ["working-directory", "working_directory"] {
                    let Some(Value::String(own)) = map.get(key) else {
                        continue;
                    };
                    match self.written_directory(own, starts.shell) {
                        None => {}
                        Some(Place::Inside(dir)) => {
                            starts.dirs.insert(dir.clone());
                            starts.start = dir;
                        }
                        Some(Place::Unknown) => {
                            let shell = starts.shell.unwrap_or(BASH_WITHOUT_ERREXIT);
                            let read = unquote(own, shell.windows).unwrap_or(own.clone());
                            self.unplaced.insert(quoted(&self.rules.rooted(&read)));
                        }
                    }
                }
                // A step's name is a label, not a command.
                for (key, item) in map {
                    match (key.as_str(), item) {
                        ("name", _) => {}
                        // A script: only these run in the step's shell, where a move matters.
                        ("run" | "command", Value::String(script)) => {
                            self.text(script, &starts, true)
                        }
                        _ => self.value(item, &starts)?,
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
}
