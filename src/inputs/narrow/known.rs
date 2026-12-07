//! What the top-level `narrow_inputs` default knows of a job's steps: the actions and CircleCI
//! steps that run nothing of the project's, the setup actions of each family, and, command by
//! command ([`super::commands`], [`super::scripts`]), the programs its scripts run. A job that
//! runs anything else keeps every family.

use super::Seen;
use super::commands::Verdict;
use super::scripts;
use crate::schema::{CigenConfig, Job, Step};
use std::collections::BTreeSet;

/// Actions that run nothing of the project's: the checkout, caches, artifacts.
const NEUTRAL_ACTIONS: &[&str] = &[
    "actions/cache",
    "actions/checkout",
    "actions/download-artifact",
    "actions/upload-artifact",
];

/// Actions that set a toolchain up, by the family they belong to.
pub(super) const SETUP_ACTIONS: &[(&str, &str)] = &[
    ("actions/setup-go", "go"),
    ("actions/setup-java", "java"),
    ("actions/setup-node", "node"),
    ("oven-sh/setup-bun", "node"),
    ("pnpm/action-setup", "node"),
    ("actions/setup-python", "python"),
    ("astral-sh/setup-uv", "python"),
    ("ruby/setup-ruby", "ruby"),
    ("actions-rust-lang/setup-rust-toolchain", "rust"),
    ("dtolnay/rust-toolchain", "rust"),
    ("Swatinem/rust-cache", "rust"),
    ("hashicorp/setup-terraform", "terraform"),
];

/// CircleCI's own steps, which run nothing of the project's.
const NEUTRAL_STEPS: &[&str] = &[
    "add_ssh_keys",
    "attach_workspace",
    "checkout",
    "persist_to_workspace",
    "setup_remote_docker",
    "store_artifacts",
    "store_test_results",
];

/// The families the job's commands are trusted to stay in, each with the command (`cargo
/// test`, `bundle exec rspec`: they run project code), or what the job runs that cigen
/// doesn't know: the top-level default leaves such a job alone.
pub(super) fn unknown(
    config: &CigenConfig,
    job: &Job,
    seen: &Seen,
) -> Result<Vec<(&'static str, String)>, String> {
    if seen.unread {
        return Err("a script cigen can't read".to_string());
    }
    let mut check = scripts::Check::new(seen);
    for command in seen.programs {
        check.command(command)?;
    }
    // The node module's frozen install runs the packages' install scripts.
    if job.modules.iter().any(|module| module.name == "node") {
        check.verdict(Verdict::Install, &[])?;
    }
    for step in &seen.steps {
        check_step(config, step)?;
    }
    let trusted: BTreeSet<(&'static str, String)> = check.trusted.into_iter().collect();
    Ok(trusted.into_iter().collect())
}

/// Whether `step` is one cigen knows: a `run` (its commands are judged), an action or a
/// CircleCI step on the lists above, a command of the config, or a `parallel:` group of such.
fn check_step(config: &CigenConfig, step: &Step) -> Result<(), String> {
    match step {
        Step::Uses(uses) => {
            let name = uses.uses.split('@').next().unwrap_or(&uses.uses);
            let known = NEUTRAL_ACTIONS.contains(&name)
                || SETUP_ACTIONS.iter().any(|(action, _)| *action == name);
            if !known {
                return Err(format!(
                    "it uses `{name}`, an action that may start any tool"
                ));
            }
            if name == "pnpm/action-setup" && uses.with.contains_key("run_install") {
                return Err(
                    "`pnpm/action-setup` with `run_install` runs installs cigen doesn't read"
                        .to_string(),
                );
            }
            Ok(())
        }
        Step::Custom(serde_yaml::Value::Mapping(map))
            if map.len() == 1 && map.contains_key("parallel") =>
        {
            let steps: Vec<Step> = serde_yaml::from_value(map["parallel"].clone())
                .map_err(|_| "it has a `parallel` group cigen can't read".to_string())?;
            steps.iter().try_for_each(|step| check_step(config, step))
        }
        Step::Custom(value) => {
            let name = match value {
                serde_yaml::Value::String(name) => Some(name.as_str()),
                serde_yaml::Value::Mapping(map) => map.keys().next().and_then(|key| key.as_str()),
                _ => None,
            };
            let known = name.is_some_and(|name| {
                NEUTRAL_STEPS.contains(&name) || config.commands.contains_key(name)
            });
            if known {
                Ok(())
            } else {
                let name = name.unwrap_or("custom");
                Err(format!("it has a `{name}` step, which cigen doesn't read"))
            }
        }
        _ => Ok(()),
    }
}
