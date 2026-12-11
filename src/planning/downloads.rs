//! Jobs that download artifacts (`actions/download-artifact`), and whether a download can pass
//! when the job that uploads it skipped its steps and uploaded nothing.

use crate::plugin::protocol::JobDefinition;
use crate::plugin::protocol::UsesStep;
use crate::plugin::protocol::step::StepType;

/// The download steps of `job`: `actions/download-artifact`, its owner and name in any case, as
/// GitHub reads them.
fn download_steps(job: &JobDefinition) -> impl Iterator<Item = &UsesStep> {
    job.steps.iter().filter_map(|step| match &step.step_type {
        Some(StepType::Uses(uses))
            if crate::action_inputs::is_action(&uses.module, "actions/download-artifact") =>
        {
            Some(uses)
        }
        _ => None,
    })
}

/// Whether the job has an `actions/download-artifact` step. A download in a script
/// (`gh run download`) goes unseen.
pub fn downloads_artifacts(job: &JobDefinition) -> bool {
    download_steps(job).next().is_some()
}

/// Whether one of `job`'s downloads can pass with nothing to download. One that names a fixed
/// artifact of this run, with no `if` and no `continue-on-error`, fails when the artifact is
/// missing, so the job passing proves the job that uploads it ran its steps. Anything else may
/// pass on nothing: `continue-on-error`, a step `if`, a `pattern` or no name (which download
/// whatever there is, maybe nothing), a name cigen can't read (an expression), or another run's
/// artifacts (`run-id`), and any option cigen doesn't know.
///
/// A step cigen expands (a `parallel:` group, a command) may hold a download cigen doesn't see
/// here, so a job with one may pass on nothing too. A download through another action, or in a
/// script, goes unseen.
pub fn may_pass_on_nothing(job: &JobDefinition) -> bool {
    let expanded = job
        .steps
        .iter()
        .any(|step| matches!(step.step_type, Some(StepType::Custom(_))));
    expanded || download_steps(job).any(|uses| !fails_when_missing(uses))
}

fn fails_when_missing(uses: &UsesStep) -> bool {
    let continues = uses
        .extra
        .get("continue-on-error")
        .is_some_and(|value| value.trim() != "false");
    uses.r#if.trim().is_empty()
        && !continues
        && match crate::action_inputs::lowercased(uses.with.iter().map(|(k, v)| (k.as_str(), v))) {
            // Keys in any case, as GitHub matches them (#668).
            Ok(with) => {
                with.get("name").is_some_and(|name| names_one(name))
                    && with.keys().all(|key| key == "name" || key == "path")
            }
            Err(_) => false,
        }
}

/// Whether a download's `name` input, as the protocol carries it (YAML text), names one
/// artifact. GitHub trims an input, and `actions/download-artifact` downloads every artifact
/// when it's empty (`name: ''`, `name:`, `name: ' '`), and succeeds when there are none. An
/// expression may come out empty too.
fn names_one(name: &str) -> bool {
    let value = serde_yaml::from_str::<serde_yaml::Value>(name)
        .unwrap_or_else(|_| serde_yaml::Value::String(name.to_string()));
    let text = match value {
        serde_yaml::Value::String(text) => text,
        serde_yaml::Value::Number(number) => number.to_string(),
        serde_yaml::Value::Bool(flag) => flag.to_string(),
        _ => return false,
    };
    !text.trim().is_empty() && !text.contains("${{")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin::protocol::Step;
    use std::collections::BTreeMap;

    fn job(with: &[(&str, &str)], r#if: &str, extra: &[(&str, &str)]) -> JobDefinition {
        let map = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
            pairs
                .iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect()
        };
        JobDefinition {
            id: "report".into(),
            steps: vec![Step {
                step_type: Some(StepType::Uses(UsesStep {
                    module: "Actions/Download-Artifact@v4".into(),
                    with: map(with),
                    r#if: r#if.into(),
                    extra: map(extra),
                    ..UsesStep::default()
                })),
            }],
            ..JobDefinition::default()
        }
    }

    #[test]
    fn only_a_fixed_name_with_nothing_to_soften_it_fails_when_missing() {
        let named = [("name", "bin"), ("path", "got")];
        assert!(downloads_artifacts(&job(&named, "", &[])));
        assert!(!may_pass_on_nothing(&job(&named, "", &[])));
        assert!(!may_pass_on_nothing(&job(
            &named,
            "",
            &[("continue-on-error", "false")]
        )));
        assert!(may_pass_on_nothing(&job(
            &named,
            "",
            &[("continue-on-error", "true")]
        )));
        assert!(may_pass_on_nothing(&job(&named, "success()", &[])));
        assert!(may_pass_on_nothing(&job(&[("path", "got")], "", &[])));
        assert!(may_pass_on_nothing(&job(&[("pattern", "bin-*")], "", &[])));
        assert!(may_pass_on_nothing(&job(
            &[("name", "${{ matrix.name }}")],
            "",
            &[]
        )));
        assert!(may_pass_on_nothing(&job(
            &[("name", "bin"), ("run-id", "1")],
            "",
            &[]
        )));
        assert!(!may_pass_on_nothing(&JobDefinition::default()));
        // An empty name downloads every artifact, and passes when there are none.
        for empty in ["''", "\"\"", "' '", "~", "null", ""] {
            let job = job(&[("name", empty), ("path", "got")], "", &[]);
            assert!(may_pass_on_nothing(&job), "{empty:?}");
        }
        assert!(!may_pass_on_nothing(&job(&[("name", "'bin'")], "", &[])));
        assert!(!may_pass_on_nothing(&job(&[("name", "7")], "", &[])));
    }

    #[test]
    fn a_step_cigen_expands_may_hold_a_download_it_cant_see() {
        let mut job = JobDefinition::default();
        job.steps.push(Step {
            step_type: Some(StepType::Custom(crate::plugin::protocol::CustomStep {
                kind: "command".into(),
                yaml: "fetch_bin".into(),
            })),
        });
        assert!(may_pass_on_nothing(&job));
    }
}
