//! Error codes: what kind of problem an error is, as a stable name an agent can match on. A
//! code never changes meaning once released; new ones may be added.

use serde::Serialize;

/// Declares the codes once, so the enum and [`ErrorCode::ALL`] can't drift apart.
macro_rules! error_codes {
    ($($(#[$doc:meta])* $variant:ident,)*) => {
        /// The kind of a config error (or `error`, for any other failure).
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
        #[serde(rename_all = "snake_case")]
        pub enum ErrorCode {
            $($(#[$doc])* $variant,)*
        }

        impl ErrorCode {
            /// Every code, in the order the docs list them.
            pub const ALL: &[ErrorCode] = &[$(Self::$variant,)*];
        }
    };
}

error_codes! {
    /// No config at the path given, or none in the project
    ConfigNotFound,
    /// A config outside the project (`--base-dir`) where the project has its own config at the path
    /// the generated `cigen hash` steps read, so CI would hash with that one
    ConfigShadowed,
    /// `--output` above the project that isn't the root of the repository it's in, where CI runs
    /// the generated steps
    OutputNotRepositoryRoot,
    /// A generated file `generate` would write that another config in the same output directory
    /// wrote, by its `Source:` header: two configs with a workflow of the same name
    GeneratedFileOwned,
    /// Both a cigen.yml and a .cigen/ directory
    BothLayouts,
    /// A config file or directory that can't be read
    Unreadable,
    /// A file that isn't valid YAML
    InvalidYaml,
    /// A `.star` file that fails: a syntax or runtime error, `fail()`, a refused `load()` or
    /// `repo.*` path, a value that isn't config, or the tick budget used up
    StarlarkError,
    /// A matrix value YAML would read as something other than what's written
    MatrixValueRewritten,
    /// A file or key that must be a mapping and isn't
    NotAMapping,
    /// A key or name that isn't a string
    NonStringKey,
    /// A file name that isn't valid UTF-8, or a config path a generated shell command can't name
    InvalidFileName,
    /// The same key, or job id, defined in two places
    DefinedTwice,
    /// A .cigen/ directory with no config.yml
    MissingConfigFile,
    /// A key cigen doesn't know, usually with the key it may be
    UnknownKey,
    /// A value of the wrong type or form
    InvalidValue,
    /// No CI provider configured
    NoProvider,
    /// A provider cigen doesn't have
    UnknownProvider,
    /// A job id starting with `cigen_`, which cigen keeps for its own jobs
    ReservedName,
    /// A job that isn't defined
    UnknownJob,
    /// The config defines no jobs
    NoJobs,
    /// A job that needs itself
    NeedsItself,
    /// A job that needs a job that isn't defined
    UnknownNeed,
    /// A job named in both a job's `needs` and its `after`
    NeedsAndAfter,
    /// A job that consumes something from a job in its `after` (an output, an artifact, a cache,
    /// the workspace), or names one of cigen's own jobs there
    AfterConsumed,
    /// A job whose `after` job has a CircleCI approval upstream of it that the job doesn't need
    /// itself, which leaving the `after` job out would leave out too
    AfterApproval,
    /// A job with both a cigen `matrix:` and a GitHub `strategy`
    MatrixAndStrategy,
    /// A workflow condition with no kind, or an empty expression
    InvalidCondition,
    /// A workflow condition its provider can't evaluate
    UnsupportedCondition,
    /// An `input_groups` entry or a job's input pattern that isn't valid
    InvalidInput,
    /// A job input naming an `@group` that isn't defined
    UnknownInputGroup,
    /// A `pass_store` URL that can't carry the run's token, or an S3 endpoint that can't carry
    /// the bucket's keys
    InsecurePassStore,
    /// A `pass_store` with both or neither of `url` and `s3`, or an `s3` setting that isn't valid
    InvalidPassStore,
    /// A `pass_store` no workflow uses
    UnusedPassStore,
    /// `skip: planner` where there's no planner (no GitHub provider, or a workflow without one)
    NoPlanner,
    /// A `planner: { runs_on }` the planner can't run on (Windows, macOS, an expression, an image)
    InvalidPlannerRunner,
    /// A `planner:` no workflow uses
    UnusedPlanner,
    /// A `planner: { gate_name }` that can't name its gate's check: at the top level, an
    /// expression, one two workflows share, or another job's name in the workflow
    InvalidGateName,
    /// An `act:` in a config that generates no GitHub Actions workflow
    UnusedAct,
    /// A workflow `runs_on` that names a container image, or that GitHub Actions doesn't run
    InvalidWorkflowRunner,
    /// A `runner_speedups: { docker_ram_disk }` that isn't a size `tmpfs` takes, or is zero
    /// (which `tmpfs` reads as no limit)
    InvalidRunnerSpeedups,
    /// A `local_clone:` cigen can't apply: `true` (no folder), a folder that isn't an absolute
    /// path, a zero `timeout`, a job whose checkout names another `ref` or `repository`, or a
    /// workflow that runs on `pull_request_target`
    InvalidLocalClone,
    /// A workflow `triggers:` that isn't valid: a bad filter pattern or cron, an empty list, or
    /// one set with a GitHub `on:` or on a provider that doesn't render it
    InvalidTriggers,
    /// A `changed_from_main:` cigen can't decide: on GitHub Actions or with a `pass_store`, on a
    /// job with `always_run`, on a job with no inputs that needs no marked job, or a job that
    /// needs a marked job without the mark
    InvalidChangedFromMain,
    /// A job that waits for others whatever their result (`after_all: finished`) set with what
    /// would let it skip or gate (`inputs`, `skip`, `changed_from_main`, `gates: true`), or one
    /// another job needs or waits for
    InvalidFinishedWait,
    /// A job's `placements:` or `when_placed:` that can't work: no top-level `placements:`, a
    /// provider other than CircleCI, a bad name, a form that drops a module's steps, a `needs`
    /// or `after` outside the workflow, or a `when_placed` placement no job defines
    InvalidPlacement,
    /// A module that isn't in the registry
    UnknownModule,
    /// A module parameter the module doesn't take
    UnknownModuleParameter,
    /// A module whose parameters, project files or order in `modules:` are wrong
    InvalidModule,
    /// A `- modules:` step that can't place its modules (one the job doesn't list, one placed
    /// twice, one before a module it needs, or a marker outside a job's own steps)
    ModulePlacement,
    /// A job that calls a reusable workflow and has a key only a job with steps can have
    ReusableCaller,
    /// A key in a job's `github:` block that GitHub doesn't allow on a job with steps, which
    /// would make GitHub refuse the whole workflow file
    UnknownGithubJobKey,
    /// A boolean key (`true:`) in a `github:` block, as a YAML 1.1 tool writes GitHub's `on:`
    BooleanGithubKey,
    /// A generated GitHub workflow file over the 512,000 bytes GitHub runs
    WorkflowTooLarge,
    /// `always_run` on a step, or on a job with no `inputs`, where it can't change anything
    MisplacedAlwaysRun,
    /// A commit flag that isn't valid (an empty subject, a name that isn't one), a
    /// `run_if_flag` naming no flag, a job that needs a flag-gated job without waiting for the
    /// same flags, or flags on a provider that doesn't read them
    InvalidFlag,
    /// A job template that isn't valid, or an `extends:` that can't take it (an unknown
    /// template, a key a template can't hold, a list set in two places that can't be merged)
    InvalidTemplate,
    /// A job's `artifacts:` that cigen can't keep with its pass: one with `retention`, one outside
    /// the checkout, one in a config with a `pass_store`, one on a matrix job, or one that overlaps
    /// another producer's for a job that needs both; or a step's own
    /// upload named `cigen-outputs-...`
    InvalidArtifacts,
    /// A step (or a job's key, such as a variable its `env:` sets) cigen can't read all of, under
    /// `strict_inputs`, with no `trust_inputs` to cover it
    RefusedStep,
    /// A job's `when_skipped:` that can never run or that takes what the skipped job makes: on a
    /// job that never skips, with no steps, reading `needs` or downloading artifacts, or in a
    /// config that generates for CircleCI
    InvalidWhenSkipped,
    /// A step that calls a command no one defines: not under `commands:`, not one of CircleCI's
    /// own steps, and not an orb's (`orb/command`)
    UnknownCommand,
    /// A CircleCI section tag (`<<# parameters.x >>`) cigen can't read: one that isn't closed,
    /// is nested, holds a `<<` that isn't a tag, is around a parameter that isn't a boolean of
    /// the command, sits in a job's own steps, or reads a parameter with no default that a call
    /// doesn't pass
    InvalidSectionTag,
    /// A job whose `toolchains` came from a template or its workflow, and whose steps run a
    /// toolchain the list leaves out
    UnlistedToolchain,
    /// A provider plugin's own error, with its code in `provider_code`
    ProviderError,
    /// Any other failure (the file system, the network)
    Error,
}

impl ErrorCode {
    /// The code as it's written in JSON.
    pub fn name(self) -> String {
        serde_json::to_value(self)
            .ok()
            .and_then(|value| value.as_str().map(str::to_string))
            .expect("a code serializes as a string")
    }
}

#[cfg(test)]
mod tests {
    use super::ErrorCode;
    use crate::config::ConfigError;

    /// The codes are a public contract: renaming one breaks every agent that matches on it.
    /// Add new codes here; never change or remove one.
    const NAMES: &[&str] = &[
        "config_not_found",
        "config_shadowed",
        "output_not_repository_root",
        "generated_file_owned",
        "both_layouts",
        "unreadable",
        "invalid_yaml",
        "starlark_error",
        "matrix_value_rewritten",
        "not_a_mapping",
        "non_string_key",
        "invalid_file_name",
        "defined_twice",
        "missing_config_file",
        "unknown_key",
        "invalid_value",
        "no_provider",
        "unknown_provider",
        "reserved_name",
        "unknown_job",
        "no_jobs",
        "needs_itself",
        "unknown_need",
        "needs_and_after",
        "after_consumed",
        "after_approval",
        "matrix_and_strategy",
        "invalid_condition",
        "unsupported_condition",
        "invalid_input",
        "unknown_input_group",
        "insecure_pass_store",
        "invalid_pass_store",
        "unused_pass_store",
        "no_planner",
        "invalid_planner_runner",
        "unused_planner",
        "invalid_gate_name",
        "unused_act",
        "invalid_workflow_runner",
        "invalid_runner_speedups",
        "invalid_local_clone",
        "invalid_triggers",
        "invalid_changed_from_main",
        "invalid_finished_wait",
        "invalid_placement",
        "unknown_module",
        "unknown_module_parameter",
        "invalid_module",
        "module_placement",
        "reusable_caller",
        "unknown_github_job_key",
        "boolean_github_key",
        "workflow_too_large",
        "misplaced_always_run",
        "invalid_flag",
        "invalid_template",
        "invalid_artifacts",
        "refused_step",
        "invalid_when_skipped",
        "unknown_command",
        "invalid_section_tag",
        "unlisted_toolchain",
        "provider_error",
        "error",
    ];

    #[test]
    fn every_code_keeps_its_name() {
        let names: Vec<String> = ErrorCode::ALL.iter().map(|code| code.name()).collect();
        assert_eq!(names, NAMES);
    }

    /// The docs' table lists every code, in order.
    #[test]
    fn the_cli_docs_list_every_code() {
        let docs = include_str!("../../docs/src/content/docs/cli.md");
        let section = &docs[docs.find("## Errors as JSON").expect("the section")..];
        let listed: Vec<&str> = section
            .lines()
            .take_while(|line| !line.starts_with("## ") || line.starts_with("## Errors"))
            .filter_map(|line| line.strip_prefix("| `"))
            .filter_map(|line| line.split('`').next())
            .collect();
        assert_eq!(listed, NAMES);
    }

    #[test]
    fn every_code_renders_as_json_with_its_name() {
        for code in ErrorCode::ALL {
            let error = ConfigError::new(*code, "message").suggest("fix");
            let json: serde_json::Value =
                serde_json::from_str(&serde_json::to_string(&error).unwrap()).unwrap();
            assert_eq!(json["code"], code.name());
            assert_eq!(json["message"], "message");
            assert_eq!(json["suggestion"], "fix");
        }
    }
}
