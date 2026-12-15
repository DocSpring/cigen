//! A step that calls a command no one defines (#763): `- prepare_tools` or `- prepare_tools: {…}`
//! where no `commands:` entry has that name. Without this check `validate` passed the config and
//! `generate` failed inside the provider, with the provider's own message and no file. Each call
//! is refused naming the command, and the job or command whose step calls it. Not checked: the
//! steps a provider runs itself (CircleCI's `checkout`, `setup_remote_docker` and the rest, and
//! GitHub's step groups), an orb's command (`orb/command`), and a name a template fills in
//! (`<< parameters.steps >>`), which the provider resolves. The steps inside a CircleCI `when:` or
//! `unless:` step are checked like any other.

use super::code::ErrorCode;
use super::error::ConfigError;
use crate::schema::{CigenConfig, Step};
use serde_yaml::Value;
use std::collections::BTreeSet;

/// Steps a provider runs itself: CircleCI's own steps, and GitHub's step groups
/// (`provider-github`'s `STEP_GROUP_KEYS`). Their names are never commands to look up.
const PROVIDER_STEPS: &[&str] = &[
    // CircleCI
    "add_ssh_keys",
    "attach_workspace",
    "checkout",
    "deploy",
    "persist_to_workspace",
    "restore_cache",
    "run",
    "save_cache",
    "setup_remote_docker",
    "store_artifacts",
    "store_test_results",
    "unless",
    "when",
    // GitHub
    "cancel",
    "parallel",
    "wait",
    "wait-all",
];

/// The checkout command the CircleCI provider adds to every config it writes.
const CIRCLECI_PROVIDER_COMMAND: &str = "cigen_shallow_checkout";

/// Every step, in a job's steps, its `when_skipped:` steps or a command's steps, that calls a
/// command no one defines. A command in `broken` failed to parse: a call to it counts as defined,
/// since the command's own error is the one to fix (#767). Run before commands are inlined, so
/// the key paths are the steps as written.
pub fn check(config: &CigenConfig, broken: &BTreeSet<String>) -> Vec<ConfigError> {
    let circleci = config
        .providers
        .iter()
        .any(|provider| provider == "circleci");
    let checker = Checker {
        config,
        circleci,
        broken,
    };
    let mut errors = Vec::new();
    for (id, job) in &config.jobs {
        let workflow = job.workflow.as_deref().unwrap_or_default();
        for (list, steps) in super::when_skipped::step_lists(job) {
            for (index, step) in steps.iter().enumerate() {
                let mut at: Vec<String> = ["workflows", workflow, "jobs", id]
                    .iter()
                    .chain(list)
                    .map(ToString::to_string)
                    .collect();
                at.push(index.to_string());
                checker.step(step, &format!("job `{id}`"), at, &mut errors);
            }
        }
    }
    for (name, command) in &config.commands {
        for (index, step) in command.steps.iter().enumerate() {
            let at = ["commands", name, "steps", &index.to_string()]
                .iter()
                .map(ToString::to_string)
                .collect();
            checker.step(step, &format!("command `{name}`"), at, &mut errors);
        }
    }
    errors
}

struct Checker<'a> {
    config: &'a CigenConfig,
    circleci: bool,
    /// Commands that failed to parse (#767): their own error is the one to fix.
    broken: &'a BTreeSet<String>,
}

impl Checker<'_> {
    fn step(&self, step: &Step, owner: &str, at: Vec<String>, errors: &mut Vec<ConfigError>) {
        if let Step::Custom(value) = step {
            self.value(value, owner, at, errors);
        }
    }

    /// Checks one step written as YAML, and the steps of a `when:` or `unless:` inside it.
    fn value(&self, step: &Value, owner: &str, at: Vec<String>, errors: &mut Vec<ConfigError>) {
        let Some((name, given)) = called(step) else {
            return;
        };
        if matches!(name, "when" | "unless")
            && let Some(Value::Sequence(steps)) = given.and_then(|given| given.get("steps"))
        {
            for (index, inner) in steps.iter().enumerate() {
                let mut at = at.clone();
                at.extend([name.to_string(), "steps".to_string(), index.to_string()]);
                self.value(inner, owner, at, errors);
            }
            return;
        }
        if self.defined(name) {
            return;
        }
        let step = at.last().cloned().unwrap_or_default();
        errors.push(
            ConfigError::new(
                ErrorCode::UnknownCommand,
                format!("step {step} of {owner} calls command `{name}`, which isn't defined"),
            )
            .at(&at)
            .suggest(self.suggestion(name)),
        );
    }

    /// Whether `name` is a command the config defines, or a step the provider runs itself.
    fn defined(&self, name: &str) -> bool {
        self.config.commands.contains_key(name)
            || self.broken.contains(name)
            || PROVIDER_STEPS.contains(&name)
            || (self.circleci && name == CIRCLECI_PROVIDER_COMMAND)
            // An orb's command, which the orb defines.
            || name.contains('/')
            // A name a template fills in, which the provider resolves.
            || name.contains("<<")
            || name.contains("${{")
    }

    fn suggestion(&self, name: &str) -> String {
        let closest = self
            .config
            .commands
            .keys()
            .map(|known| (strsim::damerau_levenshtein(name, known), known))
            .filter(|(distance, _)| *distance <= 2)
            .min();
        match closest {
            Some((_, known)) => format!("Did you mean `{known}`?"),
            None => format!(
                "Define `{name}` under `commands:` (a file `.cigen/commands/{name}.yml`), or fix \
                 the step's name."
            ),
        }
    }
}

/// The command a step calls and what it's given: `- name`, or `- name: {…}` (or `- name:` with
/// nothing after it). Any other step (a mapping with more than one key, or one whose value isn't
/// a mapping) is a provider's own form, never a call.
pub(super) fn called(step: &Value) -> Option<(&str, Option<&Value>)> {
    match step {
        Value::String(name) => Some((name.as_str(), None)),
        Value::Mapping(mapping) if mapping.len() == 1 => {
            let (key, value) = mapping.iter().next()?;
            match value {
                Value::Mapping(_) => Some((key.as_str()?, Some(value))),
                Value::Null => Some((key.as_str()?, None)),
                _ => None,
            }
        }
        _ => None,
    }
}
