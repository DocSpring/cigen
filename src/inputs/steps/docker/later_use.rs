//! A pull or tag by a reference cigen can't see (#806), then anything in the job that may run an
//! image. The pulled image is an input of that run which the job's hash doesn't cover, so the job
//! always runs (refused under strict reading).
//!
//! What may run an image can't be listed: a test suite through testcontainers or the Docker SDK,
//! `kind load`, `skopeo` from the daemon, a script by any name. So after an unseen pull, only
//! what surely runs none is allowed ([`harmless`]): another pull, push, tag or inspection, and
//! `echo`, `printf`, `true` or `:` with literal words. Any other later command, any later step
//! that isn't a run step made of those alone (a `uses:` step, a module's step, a command or orb
//! step, a `shell:` other than bash or sh, a CircleCI `background:` step), a process started in
//! the background, and an earlier action whose post step runs at the end of the job make the job
//! always run.

use super::moving::moving;
use super::runs::{commands, is_literal};
use crate::inputs::paths::{SEPARATORS, UNREADABLE};
use crate::inputs::steps::Walk;
use serde_json::Value;

/// Actions whose post step runs nothing a pulled image could reach: a checkout's cleanup and a
/// cache's save.
const QUIET_POSTS: &[&str] = &[
    "actions/checkout",
    "actions/cache",
    "actions/cache/save",
    "actions/cache/restore",
];

/// The keys a run step may have and still be read here: GitHub's and CircleCI's, apart from
/// `shell` (read on its own) and `background`, and cigen's `trust_inputs` (#857).
const RUN_STEP_KEYS: &[&str] = &[
    "run",
    "name",
    "id",
    "if",
    "env",
    "environment",
    "working-directory",
    "working_directory",
    "timeout-minutes",
    "no_output_timeout",
    "continue-on-error",
    "when",
    "command",
    "shell",
    "trust_inputs",
];

impl Walk<'_> {
    /// Reads a script's commands (`own`, then the `$( )` and `sh -c` text in it, `inner`, which
    /// runs somewhere in it) for an unseen pull and what follows it.
    pub(super) fn later_uses(&mut self, own: &[String], inner: &[String]) {
        let inner_commands = commands(inner);
        let background = own.iter().any(|token| token == "&");
        // A pull inside `$( )` may run before any of the script's own commands, and anything
        // there may run after it.
        let mut pending = self
            .unseen_pull
            .clone()
            .or_else(|| (inner_commands.iter()).find_map(|(_, words, _)| unseen_move(words)));
        for (_, words, _) in commands(own).iter().chain(&inner_commands) {
            if let Some(pull) = &pending
                && !harmless(words)
            {
                self.unplaced.insert(use_after(pull, &words.join(" ")));
            }
            if pending.is_none()
                && let Some(pull) = unseen_move(words)
            {
                if self.left_running {
                    self.unplaced.insert(use_after(
                        &pull,
                        "an earlier step's process or action that may still run",
                    ));
                }
                pending = Some(pull);
            }
        }
        if let Some(pull) = &pending
            && background
        {
            self.unplaced.insert(use_after(
                pull,
                "a process the step starts in the background",
            ));
        }
        self.unseen_pull = pending;
    }

    /// A step after an unseen pull that isn't a run step of harmless commands alone.
    pub(in crate::inputs::steps) fn later_step(&mut self, step: &Value) {
        if let Some(pull) = &self.unseen_pull
            && !harmless_step(step)
        {
            let shown = crate::inputs::steps::action_steps::step_label(step);
            self.unplaced
                .insert(use_after(pull, shown.trim_matches('`')));
        }
    }

    /// A step a module added, which cigen doesn't read: after an unseen pull, it may run the image.
    pub(in crate::inputs::steps) fn later_opaque_step(&mut self) {
        if let Some(pull) = &self.unseen_pull {
            self.unplaced
                .insert(use_after(pull, "a step a module added"));
        }
    }

    /// Notes what `step` may leave running for the steps after it: a process it starts in the
    /// background, or an action with a post step.
    pub(in crate::inputs::steps) fn note_left_running(&mut self, step: &Value) {
        self.left_running |= leaves_running(step);
    }
}

/// The refusal for `later`, after the unseen `pull`.
fn use_after(pull: &str, later: &str) -> String {
    format!(
        "`{pull}`, an image pulled by a reference cigen can't see, then `{later}`, which may run it"
    )
}

/// The command `words`, when it pulls or tags an image by a reference cigen can't see: one that
/// changes what a later run may start without the hash seeing it.
fn unseen_move(words: &[&str]) -> Option<String> {
    let (what, references) = super::moving::moving_in(words)?;
    let changes = matches!(
        what,
        super::moving::Moving::Pull | super::moving::Moving::Tag
    );
    (changes && references.iter().any(|reference| !is_literal(reference))).then(|| words.join(" "))
}

/// Whether the command `words` surely runs no image: a moving command by its own name, or
/// `echo`, `printf`, `true` or `:` with literal words.
fn harmless(words: &[&str]) -> bool {
    let Some((first, rest)) = words.split_first() else {
        return true;
    };
    let program = first.rsplit('/').next().unwrap_or(first);
    if moving(program, rest).is_some() {
        return true;
    }
    matches!(*first, "echo" | "printf" | "true" | ":")
        && rest
            .iter()
            .all(|word| !word.contains(['$', '`', UNREADABLE]))
}

/// The script of `step` when it's a run step cigen reads here, in bash or sh.
fn run_text(step: &Value) -> Option<&str> {
    let step = step.as_object()?;
    if step
        .keys()
        .any(|key| !RUN_STEP_KEYS.contains(&key.as_str()))
    {
        return None;
    }
    let shell_ok = |body: &serde_json::Map<String, Value>| {
        body.get("shell").is_none_or(|shell| {
            matches!(
                shell.as_str(),
                Some("bash" | "sh" | "/bin/bash" | "/bin/sh")
            )
        })
    };
    if !shell_ok(step) {
        return None;
    }
    match step.get("run")? {
        Value::String(text) => Some(text),
        Value::Object(body) => {
            let known = body.keys().all(|key| RUN_STEP_KEYS.contains(&key.as_str()));
            (known && shell_ok(body)).then_some(())?;
            body.get("command")?.as_str()
        }
        _ => None,
    }
}

/// Whether `step` is a run step whose every command is [`harmless`], read from its raw text: no
/// substitution, here-document or process substitution, and no process in the background.
fn harmless_step(step: &Value) -> bool {
    let Some(text) = run_text(step) else {
        return false;
    };
    if ["`", "$(", "<(", ">(", "<<"]
        .iter()
        .any(|form| text.contains(form))
    {
        return false;
    }
    let tokens = crate::inputs::paths::shell_tokens(text, false);
    if tokens
        .iter()
        .any(|token| token == "&" || token.contains(UNREADABLE))
    {
        return false;
    }
    let commands: Vec<&[String]> = tokens
        .split(|token| SEPARATORS.contains(&token.as_str()))
        .collect();
    commands
        .iter()
        .all(|command| harmless(&super::parse::without_redirections(command)))
}

/// Whether `step` may leave something running after it ends: a process in the background, a
/// CircleCI `background:` step, or an action with a post step ([`QUIET_POSTS`] aside).
fn leaves_running(step: &Value) -> bool {
    let Some(step) = step.as_object() else {
        return false;
    };
    if let Some(Value::String(uses)) = step.get("uses") {
        // GitHub reads an action's owner and name in any case (#475).
        let action = crate::action_inputs::action(uses);
        return !QUIET_POSTS.contains(&action.as_str());
    }
    let background = (step.get("run").and_then(Value::as_object))
        .and_then(|body| body.get("background"))
        .is_some_and(|value| value != &Value::Bool(false));
    let text = match step.get("run") {
        Some(Value::String(text)) => text.as_str(),
        Some(Value::Object(body)) => body.get("command").and_then(Value::as_str).unwrap_or(""),
        _ => "",
    };
    let tokens = crate::inputs::paths::shell_tokens(text, false);
    background
        || tokens
            .iter()
            .any(|token| matches!(token.as_str(), "&" | "nohup" | "setsid" | "disown"))
}

#[cfg(test)]
mod tests {
    use super::{harmless_step, leaves_running};
    use serde_json::json;

    #[test]
    fn only_a_run_step_of_moving_commands_and_literal_prints_is_harmless() {
        for step in [
            json!({"run": "docker push \"ci:${X}\""}),
            json!({"run": "echo done; true && printf 'ok\\n'", "name": "x"}),
            json!({"run": {"command": "docker tag \"a:$X\" b && docker push b"}}),
        ] {
            assert!(harmless_step(&step), "{step}");
        }
        for step in [
            json!({"run": "pytest"}),
            json!({"run": "echo \"$(pytest)\""}),
            json!({"run": "echo $X"}),
            json!({"run": "echo x | sh"}),
            json!({"run": "pytest docker push x"}),
            json!({"run": "docker push x &"}),
            json!({"run": "echo x", "shell": "python {0}"}),
            json!({"run": {"command": "echo x", "background": true}}),
            json!({"uses": "actions/setup-python@v5"}),
            json!("checkout"),
        ] {
            assert!(!harmless_step(&step), "{step}");
        }
    }

    #[test]
    fn a_background_process_or_an_actions_post_step_may_still_run() {
        assert!(leaves_running(&json!({"run": "./server &"})));
        assert!(leaves_running(
            &json!({"run": {"command": "./server", "background": true}})
        ));
        assert!(leaves_running(&json!({"uses": "some/action@v1"})));
        assert!(!leaves_running(&json!({"uses": "actions/checkout@v4"})));
        assert!(!leaves_running(&json!({"uses": "Actions/Checkout@v4"})));
        assert!(!leaves_running(&json!({"uses": "ACTIONS/CACHE/SAVE@v4"})));
        assert!(!leaves_running(&json!({"run": "make && make test"})));
    }
}
