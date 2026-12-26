//! Walking a job's steps for the files they name, from every directory each step may start in
//! or move to, and for the directories cigen can't place.
//!
//! Two passes over each script. The first follows its moves in order from where the step
//! starts, as the shell would, subshells, `pushd`, `popd` and `cd -` included: a target it can't
//! place (`$DIR`, a glob, a path that leaves the project) or a move it doesn't model refuses the
//! step, and the job's policy decides what that does (`crate::inputs::trust`): under
//! `strict_inputs`, with no `trust_inputs`, the job always runs. It reads only the config, so
//! `crate::skip_flow` gets the same answer as the hash. Steps are read in the order they run,
//! each command's where the job calls it (`ordered`). Files are looked up from every directory that pass reaches, existing
//! or not (a script may create it), and, over-including on purpose, from each `cd` target from
//! every directory reached so far, holding only directories that exist, so it stays small.

use super::paths::{Place, Rules, Shell};
use super::trust::{Origin, Policy, Refusal};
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

mod action_steps;
mod actions;
mod artifacts;
mod bash_env;
mod case_platform;
mod conditional;
mod docker;
mod env_files;
mod follow;
mod foreign;
mod github_script;
mod hook_runners;
mod job_env;
mod lines;
mod links_out;
mod matrix;
mod opaque;
mod ordered;
mod origins;
mod parameters;
mod probe;
mod restored;
mod runners;
mod scripts;
mod shells;
mod sql_env;
pub mod step_patterns;
mod text;
mod through_links;
mod trusted;
mod value;
pub(in crate::inputs) use actions::RUNS_WRITTEN_ACTION;
pub(crate) use docker::dockerfile_references;
pub(in crate::inputs) use docker::{build_arg_at, moving as moving_images, run_image_at};

/// The step `step` of the command `name` with each string that holds CircleCI section tags
/// (#812) replaced by its texts under each value `job`'s calls give, one per line, so what a
/// section the job turns off names isn't read as the job's. Other text stays as written.
pub(in crate::inputs) fn command_step_sections(
    config: &crate::schema::CigenConfig,
    job: &crate::schema::Job,
    commands: &std::collections::BTreeSet<String>,
    name: &str,
    step: &mut serde_json::Value,
) -> anyhow::Result<()> {
    fn walk(
        value: &mut serde_json::Value,
        values: &std::collections::BTreeMap<String, std::collections::BTreeSet<String>>,
    ) {
        match value {
            serde_json::Value::String(text) => {
                if let Some(texts) = parameters::sections_rendered(text, values) {
                    *text = texts.join("\n");
                }
            }
            serde_json::Value::Array(items) => items.iter_mut().for_each(|item| walk(item, values)),
            serde_json::Value::Object(map) => map.values_mut().for_each(|item| walk(item, values)),
            _ => {}
        }
    }
    if !config
        .providers
        .iter()
        .any(|provider| provider == "circleci")
    {
        return Ok(());
    }
    let mut calls = vec![serde_json::to_value(&job.steps)?];
    for command in commands {
        calls.push(serde_json::to_value(&config.commands[command].steps)?);
    }
    let values = parameters::values(name, &config.commands[name], &calls);
    walk(step, &values);
    Ok(())
}
pub use artifacts::{UNLISTED_RELEASE_CODE, needed_uploads, unlisted_releases};
pub(crate) use matrix::values as github_matrix_values;
use shells::runner_shell;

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
    /// Why each of `patterns` is there, and the step that added it (#905).
    pub pattern_reasons: BTreeMap<String, step_patterns::StepPattern>,
    /// Every directory a step is placed in, relative to the root (`dir_pins`, #701).
    pub dirs: BTreeSet<String>,
    /// What the steps refused that makes the job run every time: each refusal under
    /// `strict_inputs` that no `trust_inputs` covers (`trust`). While a step or key is read, what
    /// it alone refused so far (`Walk::as_origin`).
    pub unplaced: BTreeSet<String>,
    /// Every refusal, where it came from and what became of it (`crate::inputs::trust`).
    pub refusals: Vec<Refusal>,
    /// Whether a step of a local composite action the job uses brings in submodules at their
    /// pins (`checkout_options::checks_out_submodules`, #721): the job's hash then reads every pin,
    /// as for one of its own steps.
    pub action_submodules: bool,
    /// The images the steps start containers from, each a reference cigen sees whole: the job's
    /// hash resolves each to the digest its registry gives now (`docker::runs`, #807).
    pub images: BTreeSet<String>,
    /// The images an earlier `docker build` in the job tags, as `ImageRef` reads them: a
    /// container started from one runs the build's output, which the build's inputs cover, so
    /// it isn't looked up (`docker::runs`).
    pub built_images: BTreeSet<String>,
    /// How each Docker build's context was read: the `.dockerignore` that narrowed it, or why
    /// its whole context counts (`docker::dockerignore`, #894). `cigen explain` lists them.
    pub docker_contexts: BTreeSet<String>,
    /// What the job says about `DOCKER_BUILDKIT`, for which builder runs a Docker build
    /// (`docker::builder`).
    builder: docker::JobBuilder,
    /// The names an earlier `docker tag` in the job gave an image (`docker::tags`, #831).
    tags: docker::Tags,
    /// The tags of the script whose builds are being read (`docker::docker_builds`).
    step_tags: docker::Tags,
    /// The first command in the job that pulled or tagged an image by a reference cigen can't
    /// see (`docker::later_use`, #806).
    unseen_pull: Option<String>,
    /// The step being read, as written in the config (JSON), for its raw text
    /// (`docker::command_values`, `docker::later_use`).
    step_text: String,
    /// On CircleCI alone, whether a run step that sets no `shell:` runs in bash, which has read
    /// `$BASH_ENV` before its first command (`bash_env`, #918): the job sets no `shell` or
    /// `executor` of its own.
    bash_env_read: bool,
    /// An earlier step may have put something other than the grammar's `export` and `unset`
    /// lines in `$BASH_ENV`: one cigen read leniently (trusted, or in a job that isn't strict)
    /// mentions it outside a blanked reread. Sourcing the file again may then do something, so
    /// no later step's reread is blanked (#918).
    bash_env_unread: bool,
    /// Each variable the job's `env:` blocks set (the top-level `github:`, the workflow's, the
    /// job's, its `env:`, the most specific last), with its value when that is plain text a
    /// database client's SQL may hold (`sql_env::plain`), None otherwise (#980).
    job_sql_env: BTreeMap<String, Option<String>>,
    /// [`Walk::job_sql_env`] with the step's own `env:` over it.
    step_sql_env: BTreeMap<String, Option<String>>,
    /// The job's `env:` or a provider block may set a variable that changes what make reads or
    /// runs (`env_files::sets_make_env`): every makefile is read for every target.
    job_make_env: bool,
    /// [`Walk::job_make_env`] for the step being read: its `env:` or its script.
    step_make_env: bool,
    /// A step read so far names `$GITHUB_ENV` or `$BASH_ENV`, so it may have set any variable
    /// for the steps after it: none of the job's `env:` values is known after it (#980).
    env_written: bool,
    /// An earlier step's raw text mentions an environment file (`$GITHUB_ENV`, `$BASH_ENV`),
    /// which may give a command input's variable another value (`docker::command_values`).
    env_file_mentioned: bool,
    /// An earlier step may leave something running (`docker::later_use`).
    left_running: bool,
    /// How many of the mappings being read are a step that may not run, or may fail with the job
    /// going on (`if:`, `continue-on-error`, a CircleCI `when:`): a build in one doesn't count
    /// for `built_images`.
    conditional: usize,
    /// Every trusted step or key the walk read, refused or not.
    pub trusted: BTreeSet<Origin>,
    /// The job's `strict_inputs` and the keys it trusts.
    policy: Policy,
    /// The step or key being read.
    origin: Option<Origin>,
    /// The steps that left what refuses a later step (`origins`, #595).
    writers: Vec<origins::Writer>,
    /// A matrix job's steps as the config wrote them: each instance's step takes its origin from
    /// the written one, so a trust covers every instance and an error names the step once.
    written_steps: Vec<serde_json::Value>,
    /// The commands whose steps are being read, outermost first: a command that calls itself
    /// isn't read again.
    reading: Vec<String>,
    /// What the steps read so far left for later ones (`Carried`, `strict_moves_after`): files
    /// they wrote, by name, and directories a cache or an artifact restored into.
    outside_written: std::cell::RefCell<super::paths::Carried>,
    /// What the job's needed jobs upload, so a same-run artifact comes from a job it waits for.
    pub uploads: artifacts::Uploads,
    /// Every run of the job is on a GitHub-hosted runner, a new machine: `/tmp` holds nothing an
    /// earlier job left, so a needed job's artifact downloaded there is only that job's (#605).
    hosted: bool,
    /// Every run of the job is on Linux, whose file names are case-sensitive: the
    /// environment-file search doesn't follow a name in another letter case (`case_platform`).
    case_sensitive: bool,
    /// The config generates for CircleCI, whose own steps and orbs `foreign` checks.
    circleci: bool,
    /// The config's own commands (`.cigen/commands/`), whose steps are read one by one as the
    /// job's own (`ordered.rs`): a step that calls one isn't foreign by its name.
    own_commands: std::collections::BTreeSet<String>,
    /// How deep in a step's mappings the walk is: 0 between steps. Only a step's own mapping
    /// holds its `trust_inputs`.
    depth: usize,
    /// Variables in `env:` blocks a module of the job resolved and hashes what they name
    /// (`crate::modules::resolved_env`), each with its value trimmed: accepted as set there.
    resolved_env: Vec<(String, String)>,
    /// Where `COMPOSE_FILE` may come from for the step being read (`docker::ComposeEnv`).
    compose: docker::ComposeEnv,
    /// Where the job's checkout puts the project (`super::checkout_path`, #693).
    checkout: Option<String>,
    /// The directories an earlier step or a module installed node packages in (`runners`).
    installed: BTreeSet<String>,
    /// The files a same-run artifact from a needed job puts in the project (`restored`): the one
    /// file of an upload with a single literal path, under the directory the download writes
    /// to. A script that is one of them is fixed by that job's hash.
    artifact_files: std::cell::RefCell<BTreeSet<String>>,
    /// The directories (each ending in `/`) a same-run artifact a needed job uploads as one
    /// directory downloads into, other than the project's root (`restored`): a script under one
    /// is that job's file. A download into the root places nothing this way, since it would
    /// place every script in the project.
    artifact_dirs: std::cell::RefCell<BTreeSet<String>>,
}

/// Where a step's script may be: `start`, where it starts, `dirs`, every directory it might
/// start in, and `shell`, the shell it runs in (None on a runner whose OS cigen can't tell, such
/// as `runs-on: ${{ matrix.os }}`, with no `shell` to decide).
#[derive(Clone)]
struct Starts {
    start: String,
    dirs: BTreeSet<String>,
    shell: Option<Shell>,
    /// A `working-directory` outside the project the step runs in, quoted, which a download
    /// there lands outside of too (#746).
    outside: Option<String>,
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
            pattern_reasons: BTreeMap::new(),
            dirs: BTreeSet::new(),
            unplaced: BTreeSet::new(),
            refusals: Vec::new(),
            action_submodules: false,
            images: BTreeSet::new(),
            built_images: BTreeSet::new(),
            docker_contexts: BTreeSet::new(),
            builder: Default::default(),
            tags: Default::default(),
            step_tags: Default::default(),
            unseen_pull: None,
            step_text: String::new(),
            bash_env_read: false,
            bash_env_unread: false,
            job_sql_env: BTreeMap::new(),
            step_sql_env: BTreeMap::new(),
            job_make_env: false,
            step_make_env: false,
            env_written: false,
            env_file_mentioned: false,
            left_running: false,
            conditional: 0,
            trusted: BTreeSet::new(),
            policy: Policy::default(),
            origin: None,
            writers: Vec::new(),
            written_steps: Vec::new(),
            reading: Vec::new(),
            outside_written: Default::default(),
            uploads: artifacts::Uploads::default(),
            hosted: false,
            case_sensitive: false,
            circleci: false,
            own_commands: std::collections::BTreeSet::new(),
            depth: 0,
            resolved_env: Vec::new(),
            compose: Default::default(),
            checkout: None,
            installed: BTreeSet::new(),
            artifact_files: Default::default(),
            artifact_dirs: Default::default(),
        }
    }

    /// Counts a path inside one of `submodules` (relative to the root) by that submodule.
    pub fn with_submodules(mut self, submodules: Vec<String>) -> Self {
        self.submodules = submodules;
        self
    }

    /// The job's steps and those of the `commands` it uses, each starting at the root or a
    /// default working directory (the job's, its workflow's or the top-level `github:` block's).
    /// `job_id` is the job's id in the config, for where each refusal comes from.
    pub fn job(
        &mut self,
        config: &CigenConfig,
        job_id: &str,
        job: &Job,
        commands: &BTreeSet<String>,
    ) -> Result<()> {
        self.policy = Policy::of(config, job_id, job);
        self.written_steps = super::trust::written_steps(config, job_id, job);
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
            self.circleci = true;
        }
        self.own_commands = config.commands.keys().cloned().collect();
        let own_shell = (job.circleci.as_ref())
            .is_some_and(|block| block.get("shell").is_some() || block.get("executor").is_some());
        self.bash_env_read = config
            .providers
            .iter()
            .all(|provider| provider == "circleci")
            && !config.providers.is_empty()
            && !own_shell;
        self.bash_env_unread = false;
        self.job_containers(config, job);
        self.rules.container = job.runs_in_github_container();
        self.rules.command_inputs = (config.command_inputs(&job.inputs).unwrap_or_default())
            .into_iter()
            .filter_map(|input| input.name)
            .collect();
        self.matrix = matrix::values(job.github.as_ref());
        self.job_sql_env = sql_env::of_job(config, job);
        self.step_sql_env = self.job_sql_env.clone();
        self.job_make_env = job_make_env(config, job);
        self.step_make_env = false;
        self.env_written = false;
        self.hosted = job.github_hosted(config.default_runs_on(job));
        self.case_sensitive = case_platform::linux_only(config, job);
        self.checkout = super::checkout_path::checkout_dir(job);
        self.builder = docker::JobBuilder::of(config, job, commands);
        self.resolved_env = (crate::modules::resolved_env(config, job).into_iter())
            .map(|(name, value)| (name.to_string(), value.trim().to_string()))
            .collect();
        let blocks = [
            job.github.as_ref(),
            workflow.and_then(|workflow| workflow.github.as_ref()),
            config.github.as_ref(),
        ];
        // Each variable an `env:` sets for the job is a key of its own, which the job's
        // `trust_inputs:` can name (`env.HOME`).
        let workflow_name = job.workflow.clone().unwrap_or_default();
        let job_at = self.policy.job_at.clone();
        let mut read: BTreeSet<(String, Option<String>)> = BTreeSet::new();
        for (key, value) in &job.env {
            read.insert((key.clone(), Some(value.clone())));
            let at = [job_at.as_slice(), &["env".to_string()]].concat();
            let origin = self.policy.job_key(&format!("env.{key}"), at);
            self.as_origin(origin, |walk| {
                walk.env_vars([(key.as_str(), Some(value.as_str()))]);
                Ok(())
            })?;
        }
        let block_at: [Vec<String>; 3] = [
            [job_at.as_slice(), &["github".to_string()]].concat(),
            ["workflows", &workflow_name, "github"]
                .map(String::from)
                .to_vec(),
            vec!["github".to_string()],
        ];
        for (block, at) in blocks.iter().zip(&block_at) {
            let Some(env) = block.and_then(|block| block.get("env")?.as_mapping()) else {
                continue;
            };
            for (key, value) in env {
                let Some(key) = key.as_str() else { continue };
                read.insert((key.to_string(), value.as_str().map(str::to_string)));
                let at = [at.as_slice(), &["env".to_string()]].concat();
                let origin = self.policy.job_key(&format!("env.{key}"), at);
                self.as_origin(origin, |walk| {
                    walk.env_vars([(key, value.as_str())]);
                    Ok(())
                })?;
            }
        }
        let environments = job_env::providers(config, job);
        self.other_env(&environments, &read, &job_at)?;
        // The most specific `defaults.run.shell` decides, else the runner.
        let written = (blocks.iter().zip(&block_at)).find_map(|(block, at)| {
            let text = (*block)?
                .get("defaults")?
                .get("run")?
                .get("shell")?
                .as_str()?;
            Some((text, at))
        });
        let shell = match written {
            Some((text, at)) => {
                let at = [
                    at.as_slice(),
                    &["defaults", "run", "shell"].map(String::from),
                ]
                .concat();
                let origin = self.policy.job_key("defaults.run.shell", at);
                self.as_origin(origin, |walk| Ok(walk.shell(text)))?
            }
            None => runner_shell(job),
        };
        let mut starts = Starts {
            start: String::new(),
            dirs: BTreeSet::from([String::new()]),
            shell,
            outside: None,
        };
        let mut most_specific = None;
        let mut outside = None;
        for (block, at) in blocks.iter().zip(&block_at) {
            let Some(value) =
                block.and_then(|block| block.get("defaults")?.get("run")?.get("working-directory"))
            else {
                continue;
            };
            let key = "defaults.run.working-directory";
            let at = [
                at.as_slice(),
                &key.split('.').map(String::from).collect::<Vec<_>>(),
            ]
            .concat();
            let origin = self.policy.job_key(key, at);
            let place = self.as_origin(origin, |walk| {
                let place = match value.as_str() {
                    Some(text) => walk.written_directory(text, shell),
                    None => Some(Place::Unknown),
                };
                if place == Some(Place::Unknown) {
                    walk.unplaced
                        .insert("`defaults.run.working-directory`".to_string());
                }
                // A download there lands outside the project too (#746).
                if let Some(text) = value.as_str()
                    && place == Some(Place::Unknown)
                    && most_specific.is_none()
                    && walk.rules.leaves_project("", text)
                {
                    outside = Some("`defaults.run.working-directory`".to_string());
                }
                Ok(place)
            })?;
            let Some(place) = place else { continue };
            if let Place::Inside(dir) = &place {
                starts.dirs.insert(dir.clone());
            }
            most_specific.get_or_insert(place);
        }
        // Only the most specific one is where steps run.
        match most_specific {
            Some(Place::Inside(dir)) => starts.start = dir,
            Some(Place::Unknown) => starts.outside = outside,
            None => {}
        }
        self.steps_in_order(config, job, commands, &starts, &environments)
    }
}

/// Whether the job's `env:`, or a provider block of its own, its workflow's or the config's,
/// may set a variable that changes what make reads or runs (`env_files::sets_make_env`).
fn job_make_env(config: &CigenConfig, job: &Job) -> bool {
    let workflow = (job.workflow.as_ref()).and_then(|name| config.workflows.get(name));
    let blocks = [
        config.github.as_ref(),
        config.circleci.as_ref(),
        workflow.and_then(|workflow| workflow.github.as_ref()),
        workflow.and_then(|workflow| workflow.circleci.as_ref()),
        job.github.as_ref(),
        job.circleci.as_ref(),
    ];
    let names = job.env.keys().map(String::as_str);
    names
        .into_iter()
        .any(|name| env_files::script_sets_make_env(name) || name == "SHELL")
        || blocks.into_iter().flatten().any(|block| {
            serde_json::to_value(block).is_ok_and(|value| env_files::sets_make_env(&value))
        })
}
