//! `local_clone:` on CircleCI: on a self-hosted runner, a step before the checkout updates a bare
//! mirror of the repository in a folder on the runner and points the job's `.git` at the mirror's
//! objects (`objects/info/alternates`), so the checkout fetches only what the mirror lacks. A step
//! after it fails the job unless the checkout is exactly `$CIRCLE_SHA1`, with a clean tree. The
//! scripts are GitHub's (`cigen::local_clone_scripts`), with the host's names swapped.
//!
//! Prepare can only make a job slower or faster: every problem (no `flock`, a lock held past the
//! timeout, a failed fetch, a pull request from a fork) leaves the checkout to fetch everything
//! itself. The scripts go in two commands, written once, which each job that sets `local_clone`
//! calls around its checkout. The setting isn't in any hash: the commit checked out is the same.

use crate::context::CircleciContext;
use crate::options::CheckoutConfig;
use anyhow::{Context, Result};
use cigen::plugin::protocol::JobDefinition;
use serde_yaml::{Mapping, Value};

pub(crate) const PREPARE_COMMAND: &str = "cigen_local_clone_prepare";
pub(crate) const VERIFY_COMMAND: &str = "cigen_local_clone_verify";

/// Whether any job (or placed form) sets `local_clone`, so the config needs the commands.
pub(crate) fn any(context: &CircleciContext) -> bool {
    context
        .schema
        .jobs
        .iter()
        .any(|job| job.local_clone.is_some())
}

/// The two commands, holding the scripts in their steps' environment.
pub(crate) fn commands() -> Result<Mapping> {
    let text = format!(
        "{PREPARE_COMMAND}:
  description: |
    cigen's local clone (`local_clone:`): updates the repository's mirror in a folder on a
    self-hosted runner, and points this job's .git at its objects, so the checkout after it
    fetches only what the mirror lacks. Any problem leaves the checkout to fetch everything.
  parameters:
    mirrors:
      type: string
      description: The folder on the runner that holds the mirrors
    timeout:
      type: integer
      default: 300
      description: Seconds to wait for the mirror's lock, then for each fetch
    keyscan:
      type: string
      default: ''
      description: The hosts whose SSH keys the checkout scans, scanned here first
  steps:
    - run:
        name: Prepare local clone
        environment:
          CIGEN_LOCAL_CLONE: << parameters.mirrors >>
          CIGEN_LOCAL_CLONE_TIMEOUT: << parameters.timeout >>
          CIGEN_LOCAL_CLONE_KEYSCAN: << parameters.keyscan >>
          CIGEN_LOCAL_CLONE_SSH: ''
          CIGEN_LOCAL_CLONE_PREPARE: ''
        command: |
          export CIGEN_LOCAL_CLONE_SHA=\"$CIRCLE_SHA1\"
          (eval \"$CIGEN_LOCAL_CLONE_PREPARE\") || echo \"cigen local clone: Prepare failed, so the checkout fetches everything itself\"
{VERIFY_COMMAND}:
  description: |
    cigen's local clone (`local_clone:`): fails the job unless the checkout is exactly
    $CIRCLE_SHA1 with nothing changed, re-hashing the commit and its files when the job
    borrows objects from the mirror.
  steps:
    - run:
        name: Verify checkout
        environment:
          CIGEN_LOCAL_CLONE_VERIFY: ''
        command: |
          export CIGEN_LOCAL_CLONE_SHA=\"$CIRCLE_SHA1\"
          eval \"$CIGEN_LOCAL_CLONE_VERIFY\"
"
    );
    let mut commands: Mapping =
        serde_yaml::from_str(&text).context("the local clone's commands")?;
    for (command, variable, script) in [
        (
            PREPARE_COMMAND,
            "CIGEN_LOCAL_CLONE_PREPARE",
            cigen::local_clone_scripts::circleci_prepare(),
        ),
        (
            VERIFY_COMMAND,
            "CIGEN_LOCAL_CLONE_VERIFY",
            cigen::local_clone_scripts::circleci_verify(),
        ),
    ] {
        let environment = commands
            .get_mut(command)
            .and_then(|command| command.get_mut("steps"))
            .and_then(|steps| steps.get_mut(0))
            .and_then(|step| step.get_mut("run"))
            .and_then(|run| run.get_mut("environment"))
            .and_then(Value::as_mapping_mut)
            .context("the local clone's commands lost their environment")?;
        environment.insert(variable.into(), script.into());
    }
    // The SSH preparation every checkout path shares (`crate::ssh`), which Prepare runs before it
    // fetches.
    let environment = commands
        .get_mut(PREPARE_COMMAND)
        .and_then(|command| command.get_mut("steps"))
        .and_then(|steps| steps.get_mut(0))
        .and_then(|step| step.get_mut("run"))
        .and_then(|run| run.get_mut("environment"))
        .and_then(Value::as_mapping_mut)
        .context("the local clone's commands lost their environment")?;
    environment.insert("CIGEN_LOCAL_CLONE_SSH".into(), crate::ssh::setup().into());
    Ok(commands)
}

/// The hosts the checkout scans, as Prepare's `keyscan`.
fn keyscan(checkout: &CheckoutConfig) -> String {
    [
        (checkout.keyscan_github, "github.com"),
        (checkout.keyscan_gitlab, "gitlab.com"),
        (checkout.keyscan_bitbucket, "bitbucket.org"),
    ]
    .into_iter()
    .filter_map(|(on, host)| on.then_some(host))
    .collect::<Vec<_>>()
    .join(" ")
}

/// The job's Prepare step, before its checkout, or None.
pub(crate) fn prepare_step(job: &JobDefinition, checkout: &CheckoutConfig) -> Option<Value> {
    let clone = job.local_clone.as_ref()?;
    let mut parameters = Mapping::new();
    parameters.insert("mirrors".into(), clone.path.clone().into());
    parameters.insert("timeout".into(), u64::from(clone.timeout).into());
    let hosts = keyscan(checkout);
    if !hosts.is_empty() {
        parameters.insert("keyscan".into(), hosts.into());
    }
    let mut step = Mapping::new();
    step.insert(PREPARE_COMMAND.into(), Value::Mapping(parameters));
    Some(Value::Mapping(step))
}

/// The job's Verify step, right after its checkout, or None.
pub(crate) fn verify_step(job: &JobDefinition) -> Option<Value> {
    job.local_clone.as_ref()?;
    Some(Value::String(VERIFY_COMMAND.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Prepare fetches the mirror before any checkout, so it runs the same SSH preparation: on a
    /// runner with no known hosts its fetch would otherwise wait at ssh's prompt until `timeout`,
    /// then leave the checkout to fetch everything.
    #[test]
    fn prepare_runs_the_shared_ssh_preparation() {
        let commands = commands().unwrap();
        let environment = &commands[PREPARE_COMMAND]["steps"][0]["run"]["environment"];
        let ssh = environment["CIGEN_LOCAL_CLONE_SSH"].as_str().unwrap();
        crate::ssh::assert_prepared(ssh);
        assert_eq!(ssh, crate::ssh::setup());
        let prepare = environment["CIGEN_LOCAL_CLONE_PREPARE"].as_str().unwrap();
        assert!(
            prepare.contains(r#"eval "${CIGEN_LOCAL_CLONE_SSH-}""#),
            "{prepare}"
        );
    }
}
