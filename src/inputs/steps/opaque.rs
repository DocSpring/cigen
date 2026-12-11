//! Steps that may write into the project where cigen can't tell what (#602's fourth review): an
//! action (an artifact or a cache restored into `ci/`), a CircleCI step other than a checkout, or
//! a step a module adds. Text a later step prints from a project file (`cat ci/hosts | sudo tee
//! -a /etc/hosts`) isn't seen after one (`Carried::opaque`), so the job always runs.

use super::Walk;
use serde_json::Value;

/// The inputs of `actions/checkout` that change how it fetches, not which files it writes where.
const CHECKOUT_INPUTS: &[&str] = &[
    "fetch-depth",
    "fetch-tags",
    "persist-credentials",
    "clean",
    "lfs",
    "submodules",
    "show-progress",
    "token",
    "ssh-key",
    "ssh-known-hosts",
    "ssh-strict",
    "ssh-user",
    "set-safe-directory",
    "github-server-url",
];

impl Walk<'_> {
    /// Notes that the job ran a step that may have written into the project where cigen can't
    /// tell what, for the steps after it.
    pub(super) fn note_opaque(&self) {
        self.outside_written.borrow_mut().opaque = true;
    }

    /// [`Walk::note_opaque`] when `step`, one of the job's steps, is neither a `run:` step nor
    /// the project's own checkout.
    pub(super) fn note_opaque_step(&self, step: &Value) {
        if opaque(step) {
            self.note_opaque();
        }
    }
}

/// Whether `step` may write into the project where cigen can't tell what.
fn opaque(step: &Value) -> bool {
    match step {
        Value::String(name) => name != "checkout",
        Value::Object(map) if map.contains_key("run") => false,
        Value::Object(map) => match map.get("uses") {
            Some(Value::String(uses)) => {
                let checkout = crate::checkout_options::is_checkout(uses);
                let inputs = match map.get("with") {
                    None => true,
                    // Keys in any case, as GitHub matches them (#668).
                    Some(Value::Object(with)) => with
                        .keys()
                        .all(|key| CHECKOUT_INPUTS.contains(&key.to_ascii_lowercase().as_str())),
                    Some(_) => false,
                };
                !(checkout && inputs)
            }
            _ => true,
        },
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::opaque;
    use serde_json::json;

    #[test]
    fn only_run_steps_and_the_projects_own_checkout_are_modelled() {
        for step in [
            json!({"run": "make"}),
            json!({"name": "Build", "run": {"command": "make"}}),
            json!("checkout"),
            json!({"uses": "actions/checkout@v4"}),
            json!({"uses": "actions/checkout@v4", "with": {"fetch-depth": 0, "submodules": true}}),
        ] {
            assert!(!opaque(&step), "{step}");
        }
        for step in [
            json!({"uses": "actions/download-artifact@v4", "with": {"path": "ci"}}),
            json!({"uses": "actions/cache@v4", "with": {"path": "ci"}}),
            json!({"uses": "actions/checkout@v4", "with": {"path": "ci"}}),
            json!({"uses": "actions/checkout@v4", "with": {"repository": "o/r"}}),
            json!({"uses": "actions/checkout@v4", "with": {"ref": "main"}}),
            json!({"uses": "./.github/actions/setup"}),
            json!("attach_workspace"),
            json!({"restore_cache": {"keys": ["v1"]}}),
            json!({"attach_workspace": {"at": "."}}),
        ] {
            assert!(opaque(&step), "{step}");
        }
    }
}
