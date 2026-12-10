//! Actions that run a git hook runner (#558 review): `pre-commit/action`, `j178/prek-action`
//! and the `cloudposse/github-action-pre-commit` fork, in a step or in a local composite action's
//! steps, and a local action whose `run:` steps run one, however deeply nested.

use super::super::Walk;
use crate::inputs::paths::text_hook_runners;
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{Map, Value};

/// Actions that run a hook runner with options cigen doesn't read.
const RUNNER_ACTIONS: &[&str] = &[
    "pre-commit/action",
    "j178/prek-action",
    "cloudposse/github-action-pre-commit",
];

/// The runner action `uses` names, lowercased, if it's one.
fn runner_action(uses: &str) -> Option<String> {
    let action = (uses.trim().split('@').next().unwrap_or_default()).to_lowercase();
    let action = action.trim_end_matches('/').to_string();
    RUNNER_ACTIONS.contains(&action.as_str()).then_some(action)
}

impl Walk<'_> {
    /// A step that uses a runner action.
    pub(in crate::inputs::steps) fn pre_commit_action(&mut self, step: &Map<String, Value>) {
        let Some(Value::String(uses)) = step.get("uses") else {
            return;
        };
        if let Some(action) = runner_action(uses) {
            self.unplaced
                .insert(format!("`{action}`, whose hook runs cigen doesn't read"));
        }
    }
}

/// Why the steps of a local composite action (`runs.steps`) run a hook runner cigen can't
/// follow: a `run:` that runs one, from a folder and with options cigen doesn't see, or a
/// runner action. The walk that hashes local actions (`named/directory.rs`) asks it of every
/// one it reaches, nested ones included.
pub(in crate::inputs) fn action_steps_runner(steps: &Value) -> Option<String> {
    for step in steps.as_array()? {
        if let Some(action) = (step.get("uses").and_then(Value::as_str)).and_then(runner_action) {
            return Some(format!("uses `{action}` in a step"));
        }
        let run = step.get("run").and_then(Value::as_str).unwrap_or_default();
        if let Some((runner, _)) = text_hook_runners(run).first() {
            return Some(format!("runs `{runner}` in a step"));
        }
        if computed_command(run) {
            return Some("runs a program named by an expression or a variable in a step".into());
        }
    }
    None
}

/// Words before a command's program: openers, and wrappers that run the word after them (their
/// options skipped).
const BEFORE_PROGRAM: &[&str] = &[
    "if", "then", "elif", "else", "do", "while", "until", "!", "{", "time", "sudo", "env", "exec",
    "command", "nice", "nohup", "xargs", "timeout",
];

/// A GitHub expression, which may hold spaces: one word here.
static EXPRESSION: Lazy<Regex> = Lazy::new(|| Regex::new(r"\$\{\{.*?\}\}").expect("a valid regex"));

/// A path under an expanded directory with a literal program at its end
/// (`$GITHUB_ACTION_PATH/run.sh`, `${{ github.action_path }}/bin/x`): the literal part names it.
static UNDER_DIRECTORY: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^(?:\$\{\{\S*\}\}|\$\{?[A-Za-z_][A-Za-z0-9_]*\}?)/[^$`]+$").expect("a valid regex")
});

/// Whether a command in `run` has a program word that expands (`${{ inputs.tool }} run`,
/// `$T run`, `"$(which x)"`): it may name a hook runner, as in a job's own steps (#558 round 4).
fn computed_command(run: &str) -> bool {
    let run = EXPRESSION.replace_all(run, |found: &regex::Captures| {
        found[0].replace(char::is_whitespace, "")
    });
    // A line ending in `\` continues the command on the next.
    let run = run.replace("\\\r\n", " ").replace("\\\n", " ");
    (run.lines())
        .filter(|line| !line.trim_start().starts_with('#'))
        .flat_map(|line| line.split([';', '&', '|', '(', ')']))
        .any(|command| {
            let mut words = command.split_whitespace().skip_while(|word| {
                BEFORE_PROGRAM.contains(word)
                    || word.starts_with('-')
                    || word
                        .chars()
                        .all(|c| c.is_ascii_digit() || c == '.' || c == 's' || c == 'm')
                    || word.split_once('=').is_some_and(|(name, _)| {
                        !name.is_empty()
                            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                    })
            });
            words.next().is_some_and(|word| {
                let word = word.trim_matches(['"', '\'']);
                word.contains(['$', '`']) && !UNDER_DIRECTORY.is_match(word)
            })
        })
}

#[cfg(test)]
mod tests {
    use super::computed_command;

    #[test]
    fn a_program_word_that_expands_is_computed() {
        for run in [
            "${{ inputs.tool }} run --all-files",
            "$T run",
            "sudo \"$T\" run",
            "if $T run; then :; fi",
            "X=1 $T run",
            "timeout 30 $T run",
            "true && `which x` run",
        ] {
            assert!(computed_command(run), "{run}");
        }
        for run in [
            "$GITHUB_ACTION_PATH/check.sh",
            "\"${{ github.action_path }}/check.sh\"",
            "echo \"$T\"",
            "# $T run",
            "#$T run",
            "cd \"$D\" && make",
            "sudo apt-get install -y \\\n  libvips42 \\\n  ${{ inputs.packages }}",
        ] {
            assert!(!computed_command(run), "{run}");
        }
    }
}
