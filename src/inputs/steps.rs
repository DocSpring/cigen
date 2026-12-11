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

use super::paths::{Place, Rules, Shell};
use crate::schema::{CigenConfig, Job};
use anyhow::Result;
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
mod artifacts;
mod conditional;
mod docker;
mod env_files;
mod follow;
pub(in crate::inputs) mod hook_runners;
mod lines;
mod links_out;
mod listed;
mod matrix;
mod parameters;
mod restored;
mod shells;
mod text;
mod through_links;
mod unvouchable;
mod value;
mod vouch;
pub use artifacts::needed_uploads;
pub(crate) use matrix::values as github_matrix_values;
use shells::runner_shell;
pub use vouch::Vouched;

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
    /// What the steps read so far left for later ones (`Carried`, `strict_moves_after`): files
    /// they wrote, by name, and directories a cache or an artifact restored into.
    outside_written: std::cell::RefCell<super::paths::Carried>,
    /// What the job's needed jobs upload, so a same-run artifact comes from a job it waits for.
    pub uploads: artifacts::Uploads,
    /// The steps the config vouches for (`vouch`), in the order read.
    pub vouched: Vec<Vouched>,
    /// The entry in `vouched` of the step being read, if it's vouched for.
    vouch: Option<usize>,
    /// The command whose steps are being read, if any.
    command: Option<String>,
    /// A command's vouched step cigen couldn't read: whether it set the environment, its entry.
    command_unread: Option<(bool, usize)>,
    /// The entry in `vouched` of the last vouched step cigen couldn't read (`Vouched::later`).
    unread_vouch: Option<usize>,
    /// The label of the `run:` step being read, if any.
    step: Option<String>,
    /// Whether the steps are read again after a command's unread vouched step (`Walk::job`).
    rereading: bool,
    /// How deep in a step's mappings the walk is: 0 between steps. Only a step's own mapping
    /// may vouch for it.
    depth: usize,
    /// Whether the walk reads the commands of a git hook runner's config (`hook_runners`).
    in_hook_config: bool,
    /// Variables in `env:` blocks a module of the job resolved and hashes what they name
    /// (`crate::modules::resolved_env`), each with its value trimmed: accepted as set there.
    resolved_env: Vec<(String, String)>,
    /// The local composite actions whose steps the walk is reading, outermost first
    /// (`actions/composite.rs`).
    actions: Vec<String>,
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
            uploads: artifacts::Uploads::default(),
            vouched: Vec::new(),
            vouch: None,
            command: None,
            command_unread: None,
            unread_vouch: None,
            step: None,
            rereading: false,
            depth: 0,
            in_hook_config: false,
            resolved_env: Vec::new(),
            actions: Vec::new(),
        }
    }

    /// Counts a path inside one of `submodules` (relative to the root) by that submodule.
    pub fn with_submodules(mut self, submodules: Vec<String>) -> Self {
        self.submodules = submodules;
        self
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
        // Steps a module added are left out (`Walk::own_steps`): their text is cigen's own, each
        // module checks the parameters it puts into them as plain values, and the module's entry
        // and inputs hash them. Each step runs in a shell of its own, so moves don't carry over.
        let own: Vec<_> = (job.steps.iter().enumerate())
            .filter(|(index, _)| !job.module_steps.contains(index))
            .map(|(_, step)| step)
            .collect();
        let own = serde_json::to_value(own)?;
        self.own_steps(config, job, &starts)?;
        // Every step that may call a command: the job's own and the other commands'.
        let mut calls = vec![own];
        for name in commands {
            calls.push(serde_json::to_value(&config.commands[name].steps)?);
        }
        self.commands(config, commands, &calls, &starts)?;
        // Commands are read in name order, after the job's own steps, not in the order the job
        // runs them, so a command's vouched step cigen couldn't read may run before steps read
        // without knowing it. Read every step again, the job's own and every command's, as
        // steps after it.
        if let Some((env, index)) = self.command_unread {
            *self.outside_written.borrow_mut() = super::paths::Carried {
                unknown: true,
                unnamed: true,
                vouched_write: true,
                unknown_env: env,
                ..Default::default()
            };
            self.unread_vouch = Some(index);
            self.rereading = true;
            self.own_steps(config, job, &starts)?;
            self.commands(config, commands, &calls, &starts)?;
            self.rereading = false;
        }
        Ok(())
    }

    /// The steps of each of `commands`, and their parameters' defaults. `calls` is every step
    /// that may call one, for the values its parameters may take.
    fn commands(
        &mut self,
        config: &CigenConfig,
        commands: &BTreeSet<String>,
        calls: &[serde_json::Value],
        starts: &Starts,
    ) -> Result<()> {
        for name in commands {
            let command = &config.commands[name];
            self.parameters = parameters::values(name, command, calls);
            self.command = Some(name.clone());
            self.value(&serde_json::to_value(&command.steps)?, starts)?;
            self.parameters.clear();
            // A parameter's default fills `<< parameters.x >>` when a call leaves it out, so
            // it's read like any other step string (a call's own values are in its step). It's
            // never a step of its own, so a `vouch` in it counts for nothing.
            self.depth += 1;
            for parameter in command.parameters.values() {
                if let Some(default) = &parameter.default {
                    self.value(&serde_json::to_value(default)?, starts)?;
                }
            }
            self.depth -= 1;
            self.command = None;
        }
        Ok(())
    }
}
