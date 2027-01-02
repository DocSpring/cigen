//! The two steps the java module adds on GitHub for a job that reads the shared files: one
//! `uses:` of each of its local actions (`super::actions`), with what varies between jobs as
//! inputs. The module adds them beside the inline steps, each group marked with its form
//! (`cigen::generated::FORM_KEY`), and the GitHub provider keeps one group.
use super::Java;
use crate::modules::in_path;
use crate::modules::save_branch::{EVERY, SaveBranch};
use crate::modules::steps::{step_id, uses};
use crate::schema::Step;
use serde_yaml::Value;
use std::collections::BTreeMap;

impl Java {
    /// The id of the `java-restore` step, whose outputs `java-save` reads.
    pub(super) fn actions_id(&self) -> String {
        step_id("cigen_java", &self.path)
    }

    /// The `java-restore` step: what its steps need that varies between jobs.
    pub(super) fn restore_action(&self) -> Step {
        let setup = self.setup_java();
        let mut with = BTreeMap::new();
        for key in ["distribution", "java-version"] {
            with.insert(key.to_string(), setup[key].clone());
        }
        if self.version.floats() {
            with.insert("check-latest".to_string(), Value::from("true"));
        }
        match &self.save_branch {
            SaveBranch::Default(_) => {}
            SaveBranch::Branch(branch) => {
                with.insert("save-branch".to_string(), Value::from(branch.clone()));
            }
            SaveBranch::Every => {
                with.insert("save-branch".to_string(), Value::from(EVERY));
            }
        }
        // Left empty, the action hashes the files of a project at the root.
        let key_files = self.key_files();
        if key_files != super::actions::root_key_files() {
            with.insert(
                "maven-files".to_string(),
                Value::from(format!("${{{{ hashFiles({key_files}) }}}}")),
            );
        }
        if self.wrapper {
            with.insert(
                "wrapper-files".to_string(),
                Value::from(format!(
                    "${{{{ hashFiles('{}') }}}}",
                    in_path(&self.path, super::WRAPPER)
                )),
            );
        }
        with.insert(
            "clean".to_string(),
            Value::from(crate::generated::step_script_path(
                "java-clean",
                &self.clean(),
            )),
        );
        uses(
            "Set up Java and restore Maven's caches",
            &format!("./{}", super::actions::RESTORE),
            with,
        )
    }

    /// The `java-save` step, which reads what the `id` step found.
    pub(super) fn save_action(&self, id: &str) -> Step {
        let mut with = BTreeMap::new();
        with.insert(
            "restore".to_string(),
            Value::from(format!("${{{{ toJSON(steps.{id}.outputs) }}}}")),
        );
        uses(
            "Save Maven's caches",
            &format!("./{}", super::actions::SAVE),
            with,
        )
    }
}

/// `step` marked as one of the two forms the GitHub provider chooses between
/// (`cigen::generated::FORM_KEY`).
pub(super) fn with_form(mut step: Step, value: &str) -> Step {
    let extra = match &mut step {
        Step::Run(run) => &mut run.extra,
        Step::Uses(uses) => &mut uses.extra,
        _ => unreachable!("the java module adds only run and uses steps"),
    };
    extra.insert(crate::generated::FORM_KEY.to_string(), Value::from(value));
    step
}
