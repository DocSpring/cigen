//! A command input (#242): `{ command: <text>, name: <ENV_NAME>?, timeout: <secs>? }` in a job's
//! `inputs` or an input group. The job's hash covers the SHA-256 of what the command prints, so a
//! value that moves without a commit (a date, a release of another project) reruns the job. The
//! rules here are the ones a single entry can break; the ones that need the job (a name that
//! clashes with its `env:`, a Windows runner) are in `config::command_inputs`.

use schemars::JsonSchema;
use serde::Serialize;

/// The seconds a command may take when its input gives no `timeout`.
pub const DEFAULT_TIMEOUT: u64 = 5;
/// The most seconds a command input's `timeout` may give.
pub const MAX_TIMEOUT: u64 = 60;

/// `{ command: <text>, name: <ENV_NAME>?, timeout: <secs>? }`: cigen runs the command when it
/// hashes the job (with the planner, in the plan), and hashes what it prints.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CommandInput {
    /// The command, run as `bash --noprofile --norc -eo pipefail -c '<command>'` from the
    /// project's root with stdin closed. Its stdout, exactly as printed, goes into the hash. A
    /// failure (a non-zero exit, no output, a timeout, more than 1 MiB of output, or 64 KiB
    /// with `name`) makes the job run. `${{ … }}` and `<< … >>` are refused: cigen runs the text itself, so the CI provider
    /// never fills them in.
    pub command: String,
    /// The environment variable the job's steps get the hashed output in, with one trailing
    /// newline removed, so the build uses the value its hash covers. Not `CIGEN_*`, `GITHUB_*`,
    /// `RUNNER_*`, `NODE_OPTIONS` or `CI`, nor a variable that changes which programs or scripts
    /// later steps run (`PATH`, `BASH_ENV`, `LD_PRELOAD`, `CC` and their kin), and unique in the
    /// job. The output may then be at most 64 KiB: it travels through the plan's job outputs.
    /// Only a job that can skip gets it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "String")]
    pub name: Option<String>,
    /// Seconds the command may take, from 1 to 60 (default 5). After that its process group is
    /// killed, and the job runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "u64", range(min = 1, max = 60))]
    pub timeout: Option<u64>,
    /// Globs of the project files the command reads (`[docker/**, versions/**]`). They count as
    /// the job's own file inputs, so a change to them reruns the job whatever the command
    /// prints, and a sparse planner checkout holds their folders. Required under
    /// `planner: { checkout: sparse }`, where the command runs in a checkout without the rest.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reads: Vec<String>,
}

impl CommandInput {
    /// The seconds the command may take.
    pub fn timeout_secs(&self) -> u64 {
        self.timeout.unwrap_or(DEFAULT_TIMEOUT)
    }

    /// Reads one `inputs` entry written as a mapping, naming an unknown key or a bad value.
    pub(super) fn from_mapping(mapping: &serde_yaml::Mapping) -> Result<Self, String> {
        use serde_yaml::Value;
        let mut command = None;
        let mut name = None;
        let mut timeout = None;
        let mut reads = Vec::new();
        for (key, value) in mapping {
            match (key.as_str(), value) {
                (Some("command"), Value::String(text)) => command = Some(text.clone()),
                (Some("command"), _) => {
                    return Err("a command input's `command` must be a string".to_string());
                }
                (Some("name"), Value::String(text)) => name = Some(text.clone()),
                (Some("name"), _) => {
                    return Err(
                        "a command input's `name` must be an environment variable's name"
                            .to_string(),
                    );
                }
                (Some("timeout"), Value::Number(number)) => match number.as_u64() {
                    Some(seconds) => timeout = Some(seconds),
                    None => return Err(timeout_error(&number.to_string())),
                },
                (Some("timeout"), other) => return Err(timeout_error(&super::show(other))),
                (Some("reads"), Value::String(glob)) => reads = vec![glob.clone()],
                (Some("reads"), Value::Sequence(items)) => {
                    for item in items {
                        let Value::String(glob) = item else {
                            return Err(format!(
                                "a command input's `reads` takes globs, and `{}` isn't one: quote it",
                                super::show(item)
                            ));
                        };
                        reads.push(glob.clone());
                    }
                }
                (Some("reads"), other) => {
                    return Err(format!(
                        "a command input's `reads` takes a glob or a list of globs, not `{}`",
                        super::show(other)
                    ));
                }
                _ => {
                    return Err(format!(
                        "`{}` isn't a key of a command input: it takes `command`, `name`, \
                         `timeout` and `reads`",
                        super::show(key)
                    ));
                }
            }
        }
        let Some(command) = command else {
            return Err(
                "an `inputs` entry written as a mapping is a command input, and needs \
                 `command`: `{ command: date -u +%F }`"
                    .to_string(),
            );
        };
        let input = Self {
            command,
            name,
            timeout,
            reads,
        };
        input.check()?;
        Ok(input)
    }

    /// The rules one entry can break.
    fn check(&self) -> Result<(), String> {
        let command = &self.command;
        if command.trim().is_empty() {
            return Err(
                "a command input's `command` is empty: give the command whose output the job \
                 depends on, or remove the input"
                    .to_string(),
            );
        }
        if command.contains("${{") {
            return Err(format!(
                "command input `{command}` holds `${{{{`: cigen runs the command itself, so \
                 GitHub never fills the expression in. Read the value from an environment \
                 variable the workflow's `env:` sets"
            ));
        }
        if pipeline_value(command) {
            return Err(format!(
                "command input `{command}` holds a CircleCI `<< … >>` value: cigen runs the \
                 command itself, so CircleCI never fills it in. Read the value from an \
                 environment variable instead"
            ));
        }
        if let Some(seconds) = self.timeout
            && !(1..=MAX_TIMEOUT).contains(&seconds)
        {
            return Err(timeout_error(&seconds.to_string()));
        }
        if let Some(name) = &self.name {
            check_name(name)?;
        }
        for glob in &self.reads {
            let bad = glob.trim().is_empty()
                || glob.starts_with(['@', '!', '/'])
                || glob.split('/').any(|part| part == "..")
                || glob.contains("${{")
                || pipeline_value(glob);
            if bad {
                return Err(format!(
                    "command input `{command}` has `reads: {glob}`, which isn't a glob of \
                     project files: give paths from the project's root, such as `versions/**`"
                ));
            }
        }
        Ok(())
    }
}

fn timeout_error(found: &str) -> String {
    format!(
        "a command input's `timeout` is whole seconds from 1 to {MAX_TIMEOUT} (default \
         {DEFAULT_TIMEOUT}), not `{found}`"
    )
}

/// Whether `text` holds a CircleCI pipeline value or parameter (`<< pipeline.git.branch >>`,
/// `<<parameters.x>>`, `<< matrix.os >>`), which CircleCI fills in when it compiles the config. A
/// shell heredoc (`cat <<EOF >> out`) names no such value.
fn pipeline_value(text: &str) -> bool {
    let mut rest = text;
    while let Some(start) = rest.find("<<") {
        rest = &rest[start + 2..];
        let after = rest.trim_start();
        let word_end = after
            .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-')))
            .unwrap_or(after.len());
        let word = &after[..word_end];
        if ["pipeline.", "parameters.", "matrix."]
            .iter()
            .any(|prefix| word.starts_with(prefix))
            && after[word_end..].trim_start().starts_with(">>")
        {
            return true;
        }
    }
    false
}

/// A `name` is an environment variable's name, and not one cigen or GitHub sets.
fn check_name(name: &str) -> Result<(), String> {
    let mut chars = name.chars();
    let valid = chars
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !valid {
        return Err(format!(
            "a command input's `name` is an environment variable's name (letters, digits and \
             `_`, not starting with a digit), not `{name}`"
        ));
    }
    let upper = name.to_ascii_uppercase();
    if let Some(prefix) = ["CIGEN_", "GITHUB_", "RUNNER_"]
        .into_iter()
        .find(|prefix| upper.starts_with(prefix))
    {
        return Err(format!(
            "a command input's `name` can't start with `{prefix}` (`{name}`): cigen and the CI \
             runner set those variables themselves, and GitHub won't let `$GITHUB_ENV` overwrite \
             `GITHUB_*` or `RUNNER_*`. Pick another name"
        ));
    }
    if let Some(blocked) = BLOCKED_NAMES.iter().find(|blocked| **blocked == upper) {
        return Err(format!(
            "a command input's `name` can't be `{blocked}` (`{name}`): GitHub's runner won't \
             set it through `$GITHUB_ENV`, so the job's steps would never get it. Pick another \
             name"
        ));
    }
    // The same names a step's own `$GITHUB_ENV` line may not set to a value cigen can't read: the
    // output could point later steps at programs or scripts in a directory the job doesn't hash.
    if crate::inputs::variable_changes_commands(name)
        || crate::inputs::variable_changes_commands(&upper)
    {
        return Err(format!(
            "a command input's `name` can't be `{name}`: it changes which programs or scripts later \
             steps run, and the command's output could name ones in the project that the job \
             doesn't hash, so the job would skip after they changed. Pick another name, and have \
             a step set this variable itself"
        ));
    }
    Ok(())
}

/// Names the job's hash step can't hand its steps through `$GITHUB_ENV`, besides the `GITHUB_*`
/// and `RUNNER_*` prefixes, compared ignoring case:
///
/// - `NODE_OPTIONS`: the runner drops it (`_setEnvBlockList` in `SetEnvFileCommand`,
///   actions/runner `src/Runner.Worker/FileCommandManager.cs`), and GitHub's workflow-commands
///   docs say "`GITHUB_ENV` cannot be used to set the `NODE_OPTIONS` environment variable".
/// - `CI`: the same docs ("Setting an environment variable") say only that overwriting `CI`
///   works "currently" and is "not guaranteed", next to "You can't overwrite the value of the
///   default environment variables named `GITHUB_*` and `RUNNER_*`".
const BLOCKED_NAMES: [&str; 2] = ["NODE_OPTIONS", "CI"];

#[cfg(test)]
mod tests;

impl super::super::CigenConfig {
    /// The command inputs a job's `inputs` declare: its own, then those of each `@group` it
    /// lists (a group's nested groups included), each distinct input once, in that order.
    pub fn command_inputs(&self, inputs: &super::InputList) -> anyhow::Result<Vec<CommandInput>> {
        let mut out = Vec::new();
        let mut stack = Vec::new();
        self.collect_commands(inputs, &mut stack, &mut out)?;
        Ok(out)
    }

    fn collect_commands(
        &self,
        list: &super::InputList,
        stack: &mut Vec<String>,
        out: &mut Vec<CommandInput>,
    ) -> anyhow::Result<()> {
        for command in &list.commands {
            if !out.contains(command) {
                out.push(command.clone());
            }
        }
        for group in list
            .include
            .iter()
            .filter_map(|entry| entry.strip_prefix('@'))
        {
            if stack.iter().any(|seen| seen == group) {
                stack.push(group.to_string());
                anyhow::bail!(
                    "Input groups reference each other in a cycle: {}",
                    stack.join(" -> ")
                );
            }
            let Some(inner) = self.input_groups.get(group) else {
                anyhow::bail!("There's no input group named `{group}`");
            };
            stack.push(group.to_string());
            self.collect_commands(inner, stack, out)?;
            stack.pop();
        }
        Ok(())
    }
}
