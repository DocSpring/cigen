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

use super::paths::{
    Move, Place, Rules, Shell, cd_moves, may_change_directory, normalize, resolve, shell_tokens,
    strict_moves, unquote, words,
};
use crate::schema::{CigenConfig, Job};
use anyhow::Result;
use serde_json::Value;
use std::collections::BTreeSet;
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
mod follow;
mod matrix;
mod shells;
use shells::{quoted, runner_shell};

pub(super) struct Walk<'a> {
    /// The project, where named files are looked up; None to look only for `unplaced`.
    root: Option<&'a Path>,
    rules: Rules,
    /// Project files the steps name.
    pub files: BTreeSet<String>,
    /// What the steps name that cigen can't place: each word quoted in backticks as written,
    /// or a description.
    pub unplaced: BTreeSet<String>,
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
            files: BTreeSet::new(),
            unplaced: BTreeSet::new(),
        }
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
        self.rules.plain_matrix = matrix::plain_keys(job.github.as_ref());
        let blocks = [
            job.github.as_ref(),
            workflow.and_then(|workflow| workflow.github.as_ref()),
            config.github.as_ref(),
        ];
        self.env_keys(job.env.keys().map(String::as_str));
        for block in blocks.iter().flatten() {
            if let Some(env) = block.get("env").and_then(|env| env.as_mapping()) {
                self.env_keys(env.keys().filter_map(|key| key.as_str()));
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
        self.value(&serde_json::to_value(own)?, &starts)?;
        for name in commands {
            self.value(
                &serde_json::to_value(&config.commands[name].steps)?,
                &starts,
            )?;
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
                // A step's own working directory is relative to the workspace (on CircleCI, to
                // the job's working directory), so it starts from the root.
                let mut starts = starts.clone();
                if let Some(Value::Object(env)) = map.get("env") {
                    self.env_keys(env.keys().map(String::as_str));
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

    /// The files `text` names, from where the script may be when it names them. A `script`
    /// (a step's `run` or `command`) is placed only if the strict grammar reads all of it; the
    /// raw-text check can only refuse it more (a script the grammar reads as not moving, whose
    /// text may move, is refused too). Any other text is data the walker reads for paths.
    fn text(&mut self, text: &str, starts: &Starts, script: bool) {
        let normalized = normalize(text, self.rules.circleci());
        let read = |shell: Shell| {
            // Under `lastpipe` the last command of a pipeline runs in this shell.
            let subshell_pipes = shell.subshell_pipes && !normalized.contains("lastpipe");
            let tokens: Vec<String> = shell_tokens(text, shell.windows)
                .iter()
                .map(|token| self.rules.rooted(token))
                .collect();
            let moves = if script {
                let moves = strict_moves(&normalized, shell.windows, subshell_pipes, &self.rules);
                let reads_a_move = moves
                    .iter()
                    .any(|step| step.changes_directory() || matches!(step, Move::Unreadable(_)));
                match may_change_directory(&normalized, subshell_pipes) {
                    Some(why) if !reads_a_move => vec![Move::Unreadable(format!(
                        "{why}, which the grammar reads as no change of directory"
                    ))],
                    _ => moves,
                }
            } else {
                cd_moves(&tokens, shell.windows)
            };
            (tokens, moves)
        };
        let (mut tokens, moves) = read(starts.shell.unwrap_or(BASH_WITHOUT_ERREXIT));
        if starts.shell.is_none() && text.contains('\\') {
            // A runner that may be Windows: the script must move the same either way.
            let (windows_tokens, windows_moves) = read(Shell {
                windows: true,
                errexit: false,
                subshell_pipes: false,
            });
            if windows_moves != moves {
                self.unplaced.insert(BACKSLASH.to_string());
                return;
            }
            tokens.extend(windows_tokens);
        }
        let changes = moves.iter().filter(|step| step.changes_directory()).count();
        if changes > MAX_CDS {
            self.unplaced.insert(format!(
                "{changes} directory changes in one step (cigen follows up to {MAX_CDS})"
            ));
            return;
        }
        let targets: Vec<&String> = moves
            .iter()
            .filter_map(|step| match step {
                Move::Cd(target) | Move::Push(target) => Some(target),
                _ => None,
            })
            .collect();
        let errexit = starts.shell.is_some_and(|shell| shell.errexit);
        let followed = self.follow(&moves, &starts.start, errexit);
        let Some(root) = self.root else {
            return;
        };
        // Every directory the script might be in: those the first pass reached, existing or
        // not, then each `cd` from any of them, existing ones only.
        let mut dirs = starts.dirs.clone();
        dirs.insert(starts.start.clone());
        dirs.extend(followed);
        for target in targets {
            let reached: Vec<String> = dirs
                .iter()
                .filter_map(|from| match self.rules.directory(from, target) {
                    Place::Inside(dir) if !dirs.contains(&dir) && root.join(&dir).is_dir() => {
                        Some(dir)
                    }
                    _ => None,
                })
                .collect();
            dirs.extend(reached);
        }
        let raw = words(text);
        let shell = tokens.iter().flat_map(|token| words(token));
        let named: BTreeSet<&str> = raw.chain(shell).collect();
        for word in named {
            for dir in &dirs {
                if let Some(relative) = resolve(dir, word)
                    && root.join(&relative).is_file()
                {
                    self.files.insert(relative);
                }
            }
        }
    }
}
