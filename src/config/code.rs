//! Error codes: what kind of problem an error is, as a stable name an agent can match on. A
//! code never changes meaning once released; new ones may be added.

use serde::Serialize;

/// The kind of a config error (or `error`, for any other failure).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// No config at the path given, or none in the project
    ConfigNotFound,
    /// Both a cigen.yml and a .cigen/ directory
    BothLayouts,
    /// A config file or directory that can't be read
    Unreadable,
    /// A file that isn't valid YAML
    InvalidYaml,
    /// A matrix value YAML would read as something other than what's written
    MatrixValueRewritten,
    /// A file or key that must be a mapping and isn't
    NotAMapping,
    /// A key or name that isn't a string
    NonStringKey,
    /// A file name that isn't valid UTF-8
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
    /// A `pass_store` URL that can't carry the run's token
    InsecurePassStore,
    /// A `pass_store` no workflow uses
    UnusedPassStore,
    /// `skip: planner` where there's no planner (no GitHub provider, or a workflow without one)
    NoPlanner,
    /// A module that isn't in the registry
    UnknownModule,
    /// A module parameter the module doesn't take
    UnknownModuleParameter,
    /// A module whose parameters, project files or order in `modules:` are wrong
    InvalidModule,
    /// Any other failure (a provider, the file system, the network)
    Error,
}

impl ErrorCode {
    /// Every code, in the order the docs list them.
    pub const ALL: &[ErrorCode] = &[
        Self::ConfigNotFound,
        Self::BothLayouts,
        Self::Unreadable,
        Self::InvalidYaml,
        Self::MatrixValueRewritten,
        Self::NotAMapping,
        Self::NonStringKey,
        Self::InvalidFileName,
        Self::DefinedTwice,
        Self::MissingConfigFile,
        Self::UnknownKey,
        Self::InvalidValue,
        Self::NoProvider,
        Self::UnknownProvider,
        Self::ReservedName,
        Self::UnknownJob,
        Self::NoJobs,
        Self::NeedsItself,
        Self::UnknownNeed,
        Self::MatrixAndStrategy,
        Self::InvalidCondition,
        Self::UnsupportedCondition,
        Self::InvalidInput,
        Self::UnknownInputGroup,
        Self::InsecurePassStore,
        Self::UnusedPassStore,
        Self::NoPlanner,
        Self::UnknownModule,
        Self::UnknownModuleParameter,
        Self::InvalidModule,
        Self::Error,
    ];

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
        "both_layouts",
        "unreadable",
        "invalid_yaml",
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
        "matrix_and_strategy",
        "invalid_condition",
        "unsupported_condition",
        "invalid_input",
        "unknown_input_group",
        "insecure_pass_store",
        "unused_pass_store",
        "no_planner",
        "unknown_module",
        "unknown_module_parameter",
        "invalid_module",
        "error",
    ];

    #[test]
    fn every_code_keeps_its_name() {
        let names: Vec<String> = ErrorCode::ALL.iter().map(|code| code.name()).collect();
        assert_eq!(names, NAMES);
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
