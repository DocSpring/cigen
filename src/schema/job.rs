use schemars::JsonSchema;
use serde::de::Deserializer;
use serde::{Deserialize, Serialize};
use serde_yaml::{Mapping, Value};
use std::collections::{BTreeMap, BTreeSet};

use super::InputList;
use super::module_use::ModuleUse;
use super::step::{Artifact, Step};

/// A job, as written in a config. Unknown keys are errors; settings only one provider
/// understands go in its `github:` or `circleci:` block.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Job {
    /// Jobs that must finish first
    #[serde(default, deserialize_with = "one_or_many")]
    #[schemars(with = "OneOrMany")]
    pub needs: Vec<String>,

    /// Jobs that must succeed first (or have passed before), from which the job consumes nothing:
    /// no outputs, artifacts, caches or workspace. Generated like `needs`, and still in the
    /// job's hash, but a planned run may skip one while this job runs. Loading adds them to
    /// `needs` as well, so everything that waits on `needs` waits on them.
    #[serde(
        default,
        deserialize_with = "one_or_many",
        skip_serializing_if = "Vec::is_empty"
    )]
    #[schemars(with = "AfterValue")]
    pub after: Vec<String>,

    /// Wait for every other job in the workflow, as if each were in `after`: loading adds them,
    /// leaving out jobs with `after_all` themselves, jobs with `gates: false`, CircleCI approval
    /// jobs, and jobs that wait for this one. Jobs the plan skips drop out, as from `after`.
    /// `finished` waits for them whatever their result (`after_all: finished`): a job that
    /// reports on the run, after failures too.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[schemars(with = "AfterAllValue")]
    pub after_all: bool,

    /// Whether the job waits for its `after` jobs whatever their result (`after_all: finished`,
    /// `after: { jobs, when: finished }`; set by the loader, `config::finished`).
    #[serde(skip)]
    pub after_finished: bool,

    /// `false` leaves the job out of every `after_all` job's wait (a job that only reports on
    /// the run). It changes nothing else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gates: Option<bool>,

    /// The jobs `after_all` added to `after` (set by the loader), which `cigen explain` marks
    #[serde(skip)]
    pub after_all_added: Vec<String>,

    /// Commit flags the job waits for: it runs only when the commit sets one of them, and is
    /// left out of the pipeline otherwise
    #[serde(
        default,
        deserialize_with = "one_or_many",
        skip_serializing_if = "Vec::is_empty"
    )]
    #[schemars(with = "OneOrMany")]
    pub run_if_flag: Vec<String>,

    /// CircleCI only: the pipelines of its workflow the job runs in, in the workflow's
    /// `triggers:` terms (`pushes: ['**', '!main']`, `schedules: [nightly]`). It's left out of
    /// every other pipeline: not skipped, and the gate doesn't wait for it
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub triggers: Option<super::JobTriggers>,

    /// CircleCI only: run the job only on branches whose state of its inputs differs from the
    /// state at the branch's merge base with `main`, as recorded when that commit was pushed to
    /// `main`. A marked job without inputs follows the marked jobs it needs. It's left out of
    /// every other pipeline, `main`'s own included
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub changed_from_main: bool,

    /// Matrix build configuration
    #[serde(default)]
    pub matrix: Option<JobMatrix>,

    /// Modules the job uses, in order: `- rust` or `- rust: { components: [clippy] }`
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modules: Vec<ModuleUse>,

    /// The toolchains this job uses, each one of go, java, node, php, python, ruby, rust,
    /// terraform. The job then hashes the lockfiles and pins of only these, its modules' and
    /// those whose commands its steps name. You vouch for the list: if a script, hook, alias or
    /// tool the job runs uses another toolchain (a package script that runs `cargo`), the job
    /// skips when that toolchain's lockfile changes. Without the key a job hashes every
    /// toolchain's. `none` hashes no toolchain's: `cigen validate` refuses it when the steps
    /// run a toolchain whose pin (`/rust-toolchain.toml`) the job's `inputs` don't list.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "listed_toolchains"
    )]
    #[schemars(with = "ToolchainsSchema")]
    pub toolchains: Vec<String>,

    /// Service containers, by name from the top-level `services`
    #[serde(default)]
    pub services: Vec<String>,

    /// Environment variables: text, numbers or booleans, each passed on as text
    #[serde(default, deserialize_with = "super::env::deserialize")]
    #[schemars(with = "BTreeMap<String, super::env::EnvValue>")]
    pub env: BTreeMap<String, String>,

    /// Checkout configuration overrides (applied to the auto checkout step)
    #[serde(default)]
    #[schemars(with = "Option<BTreeMap<String, super::passed_on::PassedOnValue>>")]
    pub checkout: Option<BTreeMap<String, Value>>,

    /// Job steps
    #[serde(default)]
    pub steps: Vec<Step>,

    /// What the job's result depends on: globs, or `@group` references to `input_groups`, or
    /// `{ include: [...], exclude: [...] }`
    #[serde(default, skip_serializing_if = "InputList::is_empty")]
    pub inputs: InputList,

    /// Docker image or runner label (e.g. "rust:latest", "ubuntu-latest"), `{ built_by: <job> }`
    /// for the image another job of the workflow builds, or `{ name: <image> }`; either mapping
    /// may add `credentials: { username, password }` for a private registry
    #[serde(default = "default_image")]
    #[schemars(with = "super::image_output::ImageValue")]
    pub image: String,

    /// The image this job builds and pushes, for other jobs of its workflow to run in (`image: {
    /// built_by: <job> }`). CircleCI only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_output: Option<super::ImageOutput>,

    /// The job whose `image_output` this job runs in, from `image: { built_by: <job> }`; `image`
    /// then holds that image's name with a placeholder tag, which the plan fills in.
    #[serde(skip)]
    pub image_built_by: Option<String>,

    /// The registry login for `image`, from `image: { name: <image>, credentials }` (or
    /// `built_by`). Out of the job's hash, as it's skipped in serialization: a login doesn't
    /// change what the job runs, so rotating one reruns nothing.
    #[serde(skip)]
    pub image_credentials: Option<crate::modules::Credentials>,

    /// GitHub only: the platform a job runs on when cigen can't resolve its `runs-on`, which is an
    /// expression (`${{ fromJSON(vars.RUNNER || '"ubuntu-latest"') }}`): `linux`, `macos` or
    /// `windows`, optionally with `-x64` or `-arm64` (`linux-x64`). The planner then plans the job,
    /// and it can take `cigen_install`'s build, as it would with a label naming that platform.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runner_platform: Option<String>,

    /// Artifacts to store
    #[serde(default)]
    pub artifacts: Vec<Artifact>,

    /// Run on every push, even when nothing the job hashes changed: it never skips on a pass,
    /// and never records one. It isn't in the job's hash, so the jobs that need it still skip
    /// on theirs. Under the planner it also runs the jobs it `needs` (not those only in its
    /// `after`). It doesn't run after a failure: a job it needs that fails still stops it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub always_run: bool,

    /// Whether a step cigen refuses to read, with no `trust_inputs`, is an error (`true`) or set
    /// aside with a warning so the job can still skip (`false`). Overrides the workflow's and the
    /// project's `strict_inputs`; the default is `true`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strict_inputs: Option<bool>,

    /// The machine settings cigen applies first thing on a GitHub-hosted Linux runner: changes
    /// the workflow's and the project's `runner_speedups` key by key (`false` turns them off)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runner_speedups: Option<super::RunnerSpeedupsSetting>,

    /// On a self-hosted runner, the folder of mirrors the checkout borrows objects from:
    /// changes the workflow's and the project's `local_clone` key by key (`false` turns it off)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_clone: Option<super::LocalCloneSetting>,

    /// Why each of the job's own keys that cigen refuses (a variable an `env:` sets, such as
    /// `env.HOME`, or `defaults.run.working-directory`) is covered by the job's inputs: the key's
    /// name, then the reason. It covers only that key, never a step
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[schemars(with = "BTreeMap<String, String>")]
    pub trust_inputs: BTreeMap<String, serde_yaml::Value>,

    /// The job's `env` variables whose values only label its output (a results service's build
    /// nonce), each with the reason: the variable's name, then why the job's work never reads the
    /// value. Their values leave the job's hash, so a `<< pipeline.id >>` there doesn't stop the
    /// job skipping. Everything else in the job still counts as before. CircleCI only, so far
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[schemars(with = "BTreeMap<String, String>")]
    pub label_env: BTreeMap<String, serde_yaml::Value>,

    /// `in_job` takes the job out of its workflow's planner (`skip: planner`), so it checks its
    /// own pass after it starts, as without a planner. `false` says a job without `inputs` runs
    /// on every commit on purpose: `cigen validate` then doesn't warn about it
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<super::job_skip::JobSkip>")]
    pub skip: Option<super::workflow::SkipMode>,

    /// Whether the job says `skip: false` (set by the loader, `config::skip_false`).
    #[serde(skip)]
    pub skip_false: bool,

    /// Steps that run in the job's place when it skips (GitHub Actions): `{ checkout, steps }`.
    /// They aren't in the job's hash, and never record a pass
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when_skipped: Option<super::WhenSkipped>,

    /// Job templates (top-level `templates:`) whose settings the job starts from, in order: a
    /// later one's value wins, and the job's own wins over all of them. Loading merges them in,
    /// so the job is hashed as merged; the names alone aren't hashed.
    #[serde(default, deserialize_with = "one_or_many", skip_serializing)]
    #[schemars(with = "OneOrMany", transform = readable)]
    pub extends: Vec<String>,

    /// Keys passed untouched to the GitHub Actions job
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<BTreeMap<String, super::passed_on::PassedOnValue>>")]
    pub github: Option<Mapping>,

    /// Keys passed untouched to the CircleCI job
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<BTreeMap<String, super::passed_on::PassedOnValue>>")]
    pub circleci: Option<Mapping>,

    /// The entries of `circleci: { context }` with `when:` (set by the loader,
    /// `config::pipeline_contexts`), which leaves their names in the block: each is attached only
    /// in the pipelines its `when:` names (#1119). In the job's hash and definition digest.
    #[serde(default, skip_deserializing, skip_serializing_if = "Vec::is_empty")]
    #[schemars(skip)]
    pub pipeline_contexts: Vec<PipelineContext>,

    /// CircleCI only: the job's other forms, by placement name. The setup job runs the job in
    /// one of them when the top level's `placements: { command }` places it there, and as
    /// written otherwise. Each form has a hash of its own
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub placements: BTreeMap<String, super::PlacedForm>,

    /// CircleCI only: run the job only when the setup job placed some job under one of these
    /// placements. It gets those jobs' names in `CIGEN_PLACED_JOBS`
    #[serde(
        default,
        deserialize_with = "one_or_many",
        skip_serializing_if = "Vec::is_empty"
    )]
    #[schemars(with = "OneOrMany")]
    pub when_placed: Vec<String>,

    /// The placement this form of the job is for (set by `config::placements::place`), in its
    /// hash and definition digest
    #[serde(default, skip_deserializing, skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub placed: Option<String>,

    /// A placed form's own `needs`, for its `requires` (set by `place`). Its `needs` holds those
    /// and the default form's, which its hash takes in
    #[serde(skip)]
    pub placed_needs: Option<Vec<String>>,

    /// Each placement's definition digest, for the placed forms the generated config holds (set
    /// by `generate`)
    #[serde(skip)]
    pub placement_digests: BTreeMap<String, String>,

    /// Where each setting its templates touched came from (set by the loader), for
    /// `cigen explain`
    #[serde(skip)]
    pub template_origins: Vec<super::template::TemplateOrigin>,

    /// Where `toolchains` came from when the job didn't write it (set by the loader): `template
    /// rust` or `workflow ci`. A list nobody wrote looking at the job's steps is checked against
    /// them (`config::narrow`)
    #[serde(skip)]
    pub toolchains_from: Option<String>,

    /// For each of `steps`, the index of the step the job wrote, and the command that put it in
    /// (set by the loader when a command with `- modules:` was put in, #436; empty otherwise),
    /// so an error names the step as written
    #[serde(skip)]
    pub step_sources: Vec<(usize, Option<String>)>,

    /// Workflow this job belongs to (set by the loader)
    #[serde(skip)]
    pub workflow: Option<String>,

    /// Whether the config wrote `image:` (set by the loader). Without it, `image` holds the
    /// default `ubuntu-latest`, and the job runs on its workflow's `runs_on` if it has one.
    #[serde(skip)]
    pub image_written: bool,

    /// Stage this job belongs to (set by the loader from its id)
    #[serde(skip)]
    pub stage: Option<String>,

    /// Digest of the job's module expansions (set when modules are expanded for generation)
    #[serde(skip)]
    pub modules_digest: Option<String>,

    /// Whether the job's modules float a Rust channel (set when modules are expanded for
    /// generation): only then can a plan hand it the manifests it resolved.
    #[serde(skip)]
    pub floats_rust: bool,

    /// The job's definition digest (`hashing::definition`), set by `generate` before it
    /// changes the config, and passed to `cigen hash` so it can tell a stale workflow (#671)
    #[serde(skip)]
    pub definition_digest: Option<String>,

    /// The indices of the `steps` its modules added (set when modules are expanded for
    /// generation). Their text is cigen's own, with parameters checked as
    /// plain values, so the strict shell grammar doesn't read them (`crate::inputs::steps`).
    #[serde(skip)]
    pub module_steps: BTreeSet<usize>,

    /// The keys of the GitHub job its modules set (kache's write `environment`), which the job's
    /// own `github:` can't set too (`crate::modules::expand`). Set with `module_steps`.
    #[serde(skip)]
    pub module_github_keys: BTreeSet<String>,

    /// The entry of a cigen `matrix:` instance (empty otherwise), which its generated hash step
    /// passes to `cigen hash --matrix`
    #[serde(skip)]
    pub matrix_entry: BTreeMap<String, String>,

    /// The name a cigen `matrix:` instance is generated as (`test-a`), set where the instance
    /// replaces its job: what its `cigen hash --runs-on` value is keyed by
    #[serde(skip)]
    pub matrix_instance: Option<String>,

    /// The cigen `matrix:` job an instance replaces in a hash step's view of the config, so the
    /// view still has every instance by name for other jobs' needs (`orchestrator::job_instances`)
    #[serde(skip)]
    #[schemars(skip)]
    pub matrix_source: Option<Box<Job>>,

    /// The job's id in the config (`build/test`), set when the core expands jobs for a provider
    /// and names them by what they're generated as (`test`, or `build_test` with `stage_prefix`)
    #[serde(skip)]
    pub config_id: Option<String>,
}

impl Job {
    /// The job's block for one provider, if it has one.
    pub fn provider_block(&self, provider: &str) -> Option<&Mapping> {
        match provider {
            "github" => self.github.as_ref(),
            "circleci" => self.circleci.as_ref(),
            _ => None,
        }
    }
}

// For the JSON schema only: loading reads the mapping itself (`config::finished::take`).
/// The jobs a job waits for: a name, a list, or the list with when they count as done.
#[derive(JsonSchema)]
#[serde(untagged)]
#[allow(dead_code)]
pub(super) enum AfterValue {
    One(String),
    Many(Vec<String>),
    /// `{ jobs: [...], when: finished }`: wait for them whatever their result
    When {
        /// The jobs, by name
        jobs: OneOrMany,
        /// `finished`: whatever their result. Without it, as a plain list
        when: AfterWhen,
    },
}

/// When an `after` job counts as done.
#[derive(JsonSchema)]
#[serde(rename_all = "snake_case")]
#[allow(dead_code)]
pub(super) enum AfterWhen {
    /// Whatever its result: passed, failed or skipped
    Finished,
}

// For the JSON schema only (`config::finished::take`).
/// `true`, or `finished` to wait for every job whatever its result.
#[derive(JsonSchema)]
#[serde(untagged)]
#[allow(dead_code)]
pub(super) enum AfterAllValue {
    Bool(bool),
    When(AfterWhen),
}

/// A string or a list of strings.
#[derive(Deserialize, JsonSchema)]
#[serde(untagged)]
pub(super) enum OneOrMany {
    One(String),
    Many(Vec<String>),
}

pub(super) fn one_or_many<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(match Option::<OneOrMany>::deserialize(deserializer)? {
        Some(OneOrMany::One(value)) => vec![value],
        Some(OneOrMany::Many(values)) => values,
        None => Vec::new(),
    })
}

pub(crate) fn default_image() -> String {
    "ubuntu-latest".to_string()
}

/// `toolchains: none`, held in [`Job::toolchains`] as this one word.
pub const NO_TOOLCHAINS: &str = "none";

/// `toolchains`' shape for the schema: a list that names at least one, or `none`.
#[derive(JsonSchema)]
#[serde(untagged)]
#[allow(dead_code)]
pub(super) enum ToolchainsSchema {
    None(NoToolchains),
    List(#[schemars(length(min = 1))] Vec<String>),
}

/// The word `none`.
#[derive(JsonSchema)]
#[allow(dead_code)]
pub(super) enum NoToolchains {
    #[serde(rename = "none")]
    None,
}

/// A `toolchains` list, which must name at least one, or `none`: an empty list (`[]`, or the
/// key alone) would read as a statement and narrow nothing, so a job that uses no toolchain
/// says `none`.
fn listed_toolchains<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<String>, D::Error> {
    #[derive(serde::Deserialize)]
    #[serde(untagged)]
    enum Listed {
        Word(String),
        List(Vec<String>),
    }
    let listed: Option<Listed> = serde::Deserialize::deserialize(deserializer)?;
    match listed {
        Some(Listed::Word(word)) if word == NO_TOOLCHAINS => Ok(vec![word]),
        Some(Listed::Word(word)) => Err(serde::de::Error::custom(format!(
            "`toolchains: {word}` isn't a list: list the toolchains the job uses (`toolchains: [{word}]`), or write `toolchains: none`"
        ))),
        Some(Listed::List(names)) if names.iter().any(|name| name == NO_TOOLCHAINS) => {
            Err(serde::de::Error::custom(
                "`none` in a `toolchains` list: write `toolchains: none` on its own, not in a list",
            ))
        }
        Some(Listed::List(names)) if !names.is_empty() => Ok(names),
        _ => Err(serde::de::Error::custom(
            "`toolchains` is empty: list the toolchains the job uses (`toolchains: [ruby, node]`), write `toolchains: none` for a job that uses none, or remove the key",
        )),
    }
}

/// A workflow's `toolchains`, read as a job's.
pub(super) fn listed_workflow_toolchains<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Vec<String>>, D::Error> {
    listed_toolchains(deserializer).map(Some)
}

impl Job {
    /// Whether the job says `toolchains: none`.
    pub fn no_toolchains(&self) -> bool {
        self.toolchains == [NO_TOOLCHAINS]
    }
}

mod matrix;
pub use matrix::{EntrySettings, JobMatrix, MatrixScalar, describe_row};

#[cfg(test)]
mod tests;

/// `extends` isn't serialized (so it isn't hashed), which schemars marks `writeOnly`; it's an
/// ordinary setting in a config file.
fn readable(schema: &mut schemars::Schema) {
    schema.remove("writeOnly");
}

/// A CircleCI context the job takes only in some pipelines (#1119).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PipelineContext {
    /// The context's name, as CircleCI knows it.
    pub name: String,
    /// The pipelines it's attached in, in the terms of a job's `triggers:`.
    pub when: super::JobTriggers,
    /// Why the job's result doesn't depend on it: a trusted context is left out of the job's
    /// hash, so passes are shared between pipelines with and without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trust: Option<String>,
}
