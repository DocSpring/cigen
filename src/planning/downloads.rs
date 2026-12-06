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
            if uses
                .module
                .trim()
                .to_ascii_lowercase()
                .starts_with("actions/download-artifact@") =>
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
pub fn may_pass_on_nothing(job: &JobDefinition) -> bool {
    download_steps(job).any(|uses| !fails_when_missing(uses))
}

fn fails_when_missing(uses: &UsesStep) -> bool {
    let name = uses.with.get("name").map(|name| name.trim());
    let continues = uses
        .extra
        .get("continue-on-error")
        .is_some_and(|value| value.trim() != "false");
    uses.r#if.trim().is_empty()
        && !continues
        && name.is_some_and(|name| !name.is_empty() && !name.contains("${{"))
        && uses.with.keys().all(|key| key == "name" || key == "path")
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
    }
}
