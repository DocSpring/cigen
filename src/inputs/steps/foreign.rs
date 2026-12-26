//! Steps that may write anywhere outside the project, from files cigen can't name (STATUS 58):
//! an action cigen doesn't model (a third-party cache such as `Swatinem/rust-cache`, a fork of
//! `actions/cache`, a JavaScript or Docker action), and on CircleCI `restore_cache` and an orb's
//! command. A later command naming a path outside the project makes the job always run, unless
//! it's a utility that never runs its operands (`Carried::foreign`). The restores cigen reads (`actions/cache` and the rest) note where they
//! write instead (`restored`). A CircleCI `attach_workspace` holds what the jobs it needs
//! persisted, whose hashes are in its own.

use super::Walk;
use serde_json::Value;

/// Actions that write outside the project only what cigen models: the project's checkout, an
/// upload, a cache's save, and the restores whose `path:` the walk reads (`restored`).
const MODELLED: &[&str] = &[
    "actions/checkout",
    "actions/upload-artifact",
    "actions/cache",
    "actions/cache/restore",
    "actions/cache/save",
    "actions/download-artifact",
];

/// Setup actions, besides `actions/setup-*`, that install a toolchain by the version they're
/// given, as cigen's modules use them.
const SETUP: &[&str] = &[
    "ruby/setup-ruby",
    "pnpm/action-setup",
    "astral-sh/setup-uv",
    "taiki-e/install-action",
];

/// CircleCI's own steps that write outside the project nothing cigen doesn't model. The steps a
/// `when` or `unless` holds are read as the job's own, each checked in turn.
const CIRCLECI_STEPS: &[&str] = &[
    "add_ssh_keys",
    "attach_workspace",
    "checkout",
    "deploy",
    "persist_to_workspace",
    "run",
    "save_cache",
    "setup_remote_docker",
    "store_artifacts",
    "store_test_results",
    "unless",
    "when",
];

impl Walk<'_> {
    /// Notes that a step may have written anywhere outside the project, for the steps after it.
    pub(super) fn note_foreign(&self) {
        self.outside_written.borrow_mut().foreign = true;
    }

    /// Notes `step`, one of the job's steps, when it may write anywhere outside the project.
    pub(super) fn foreign_step(&self, step: &Value) {
        if self.circleci {
            self.circleci_step(step);
        }
        if let Some(Value::String(uses)) = step.get("uses")
            && !self.modelled(uses)
        {
            self.note_foreign();
        }
    }

    /// Whether the action `uses` writes outside the project only what cigen models.
    fn modelled(&self, uses: &str) -> bool {
        // A local action is read where it's used (`local_action`): a composite action's steps
        // as the job's own, each checked in turn, and any other noted there.
        if uses.trim().starts_with("./") {
            return true;
        }
        let action = crate::action_inputs::action(uses);
        MODELLED.contains(&action.as_str())
            || SETUP.contains(&action.as_str())
            || action.starts_with("actions/setup-")
    }

    /// Notes a CircleCI step that may write anywhere outside the project: `restore_cache`, whose
    /// paths are the ones a save recorded, and an orb's command or one cigen doesn't know. A call
    /// of the config's own command isn't one: its steps are read in turn, each checked here.
    fn circleci_step(&self, step: &Value) {
        let name = match step {
            Value::String(name) => name,
            Value::Object(map) if map.len() == 1 => map.keys().next().expect("one key"),
            _ => return,
        };
        if !CIRCLECI_STEPS.contains(&name.as_str()) && !self.own_commands.contains(name) {
            self.note_foreign();
        }
    }
}
