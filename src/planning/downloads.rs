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

/// Actions that never download an artifact. Any other may (a composite or third-party action can
/// call `actions/download-artifact` itself); a download in a script goes unseen.
const NEVER_DOWNLOAD: [&str; 4] = [
    "actions/checkout@",
    "actions/upload-artifact@",
    "actions/cache",
    "actions/setup-",
];

/// What each step of `job` may upload: an `actions/upload-artifact` step's name, or None for
/// another action or a step cigen expands, which may upload anything
/// ([`super::producers::may_upload`]).
fn uploads(job: &JobDefinition) -> Vec<Option<String>> {
    (job.steps.iter())
        .filter_map(|step| match &step.step_type {
            Some(StepType::Uses(uses))
                if crate::action_inputs::is_action(&uses.module, "actions/upload-artifact") =>
            {
                // Without a name, `actions/upload-artifact` uploads `artifact`.
                Some(Some(
                    input(uses, "name").unwrap_or_else(|| "artifact".to_string()),
                ))
            }
            // Any other action may upload, as may a step cigen expands.
            _ if super::producers::may_upload(&JobDefinition {
                steps: vec![step.clone()],
                ..Default::default()
            }) =>
            {
                Some(None)
            }
            _ => None,
        })
        .collect()
}

/// A download's or upload's input, as text: None when it's unset or set twice in two cases.
fn input(uses: &UsesStep, name: &str) -> Option<String> {
    let with =
        crate::action_inputs::lowercased(uses.with.iter().map(|(k, v)| (k.as_str(), v))).ok()?;
    let value = with.get(name)?;
    Some(match serde_yaml::from_str::<serde_yaml::Value>(value) {
        Ok(serde_yaml::Value::String(text)) => text,
        _ => value.to_string(),
    })
}

/// Whether a download (its `name`, None for a pattern or none) could fetch an upload (its name,
/// None for one cigen can't see): both literal and different is the only miss.
fn could_fetch(download: &Option<String>, upload: &Option<String>) -> bool {
    match (download, upload) {
        (Some(download), Some(upload)) => {
            download.contains("${{") || upload.contains("${{") || download.trim() == upload.trim()
        }
        _ => true,
    }
}

/// The jobs `job` may download artifacts from that the planner wouldn't run with it (through
/// `actions/download-artifact`, another action or a step cigen expands): each job it
/// waits for, directly or not, that it reaches only across some job's `after` (a planned run may
/// skip those while it runs), and that may upload an artifact one of its downloads could fetch.
/// The planner runs each with it, as if it needed that job (known problem 48 before): skipped,
/// such a job uploads nothing, and the download finds nothing. Its own `after` jobs are among
/// them, though `cigen generate` refuses a download across one already (`after_checks`).
pub fn downloads_across_after<'a>(job: &JobDefinition, jobs: &'a [JobDefinition]) -> Vec<&'a str> {
    let downloads: Vec<Option<String>> = (job.steps.iter())
        .filter_map(|step| match &step.step_type {
            Some(StepType::Uses(uses))
                if crate::action_inputs::is_action(&uses.module, "actions/download-artifact") =>
            {
                Some(match input(uses, "pattern") {
                    Some(_) => None,
                    None => input(uses, "name").filter(|name| !name.trim().is_empty()),
                })
            }
            // Another action may download anything (a wrapper), as may a step cigen expands.
            Some(StepType::Uses(uses)) => {
                let module = uses.module.trim().to_ascii_lowercase();
                (!NEVER_DOWNLOAD
                    .iter()
                    .any(|prefix| module.starts_with(prefix)))
                .then_some(None)
            }
            Some(StepType::Custom(_)) => Some(None),
            _ => None,
        })
        .collect();
    if downloads.is_empty() {
        return Vec::new();
    }
    let find = |id: &str| -> Vec<&'a JobDefinition> {
        (jobs.iter())
            .filter(|candidate| candidate.id == id || candidate.config_id == id)
            .collect()
    };
    // Every job it waits for, and those it reaches over needs no `after` holds.
    let walk = |consuming: bool| {
        let mut seen: std::collections::BTreeSet<&str> = std::collections::BTreeSet::new();
        let mut queue: Vec<(&JobDefinition, &str)> =
            job.needs.iter().map(|need| (job, need.as_str())).collect();
        while let Some((from, need)) = queue.pop() {
            if consuming && from.after.iter().any(|after| after == need) {
                continue;
            }
            for candidate in find(need) {
                if seen.insert(candidate.id.as_str()) {
                    queue.extend(
                        candidate
                            .needs
                            .iter()
                            .map(|next| (candidate, next.as_str())),
                    );
                }
            }
        }
        seen
    };
    let runs_with_it = walk(true);
    let mut found: Vec<&'a str> = Vec::new();
    for id in walk(false) {
        if runs_with_it.contains(id) {
            continue;
        }
        for candidate in find(id).into_iter().filter(|candidate| candidate.id == id) {
            let fetched = (uploads(candidate).iter()).any(|upload| {
                downloads
                    .iter()
                    .any(|download| could_fetch(download, upload))
            });
            if fetched {
                found.push(candidate.id.as_str());
            }
        }
    }
    found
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

    /// A job `id` that needs `needs`, has `after` among them, and runs `steps`.
    fn node(id: &str, needs: &[&str], after: &[&str], steps: Vec<Step>) -> JobDefinition {
        JobDefinition {
            id: id.into(),
            config_id: id.into(),
            needs: needs.iter().map(|need| need.to_string()).collect(),
            after: after.iter().map(|need| need.to_string()).collect(),
            steps,
            ..JobDefinition::default()
        }
    }

    fn uses(module: &str, with: &[(&str, &str)]) -> Step {
        Step {
            step_type: Some(StepType::Uses(UsesStep {
                module: module.into(),
                with: (with.iter())
                    .map(|(key, value)| (key.to_string(), value.to_string()))
                    .collect(),
                ..UsesStep::default()
            })),
        }
    }

    /// `build` (uploading with `upload`) ← `lint` (`after: [build]`) ← `report` (needs `lint`,
    /// downloading with `download`): which jobs `report` downloads from across an `after`.
    fn across(upload: Step, download: &[(&str, &str)]) -> Vec<String> {
        let jobs = vec![
            node("build", &[], &[], vec![upload]),
            node("lint", &["build"], &["build"], vec![]),
            node(
                "report",
                &["lint"],
                &[],
                vec![uses("actions/download-artifact@v4", download)],
            ),
        ];
        let report = jobs[2].clone();
        (downloads_across_after(&report, &jobs).into_iter())
            .map(str::to_string)
            .collect()
    }

    #[test]
    fn a_job_downloaded_from_across_an_after_runs_with_the_downloader() {
        let upload = |name: &str| uses("actions/upload-artifact@v4", &[("name", name)]);
        let build = vec!["build".to_string()];
        assert_eq!(across(upload("dist"), &[("name", "dist")]), build);
        assert_eq!(
            across(upload("dist"), &[("name", "other")]),
            Vec::<String>::new()
        );
        assert_eq!(across(upload("dist"), &[("pattern", "x*")]), build);
        assert_eq!(across(upload("dist"), &[]), build);
        assert_eq!(
            across(upload("${{ matrix.os }}"), &[("name", "other")]),
            build
        );
        assert_eq!(
            across(
                uses("actions/upload-artifact@v4", &[]),
                &[("name", "artifact")]
            ),
            build
        );
        assert_eq!(
            across(uses("someone/uploads@v1", &[]), &[("name", "other")]),
            build
        );
        assert_eq!(
            across(uses("actions/checkout@v4", &[]), &[("name", "dist")]),
            Vec::<String>::new()
        );

        // A job it reaches through needs no `after` holds runs with it already.
        let jobs = vec![
            node("build", &[], &[], vec![upload("dist")]),
            node("lint", &["build"], &["build"], vec![]),
            node(
                "report",
                &["lint", "build"],
                &[],
                vec![uses("actions/download-artifact@v4", &[])],
            ),
        ];
        assert!(downloads_across_after(&jobs[2], &jobs).is_empty());
        // Another action, or a step cigen expands, may download anything; checkout and the
        // like never do.
        let with_steps = |steps: Vec<Step>| {
            let jobs = vec![
                node("build", &[], &[], vec![upload("dist")]),
                node("lint", &["build"], &["build"], vec![]),
                node("report", &["lint"], &[], steps),
            ];
            (downloads_across_after(&jobs[2], &jobs).into_iter())
                .map(str::to_string)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            with_steps(vec![uses("someone/fetch-artifacts@v1", &[])]),
            build
        );
        let expanded = Step {
            step_type: Some(StepType::Custom(Default::default())),
        };
        assert_eq!(with_steps(vec![expanded]), build);
        let never = vec![
            uses("actions/checkout@v4", &[]),
            uses("Actions/Setup-Node@v4", &[]),
            uses("actions/cache@v4", &[]),
            uses("actions/upload-artifact@v4", &[("name", "x")]),
        ];
        assert_eq!(with_steps(never), Vec::<String>::new());
        // And a job that downloads nothing adds none.
        let jobs = vec![
            node("build", &[], &[], vec![upload("dist")]),
            node("report", &["build"], &["build"], vec![]),
        ];
        assert!(downloads_across_after(&jobs[1], &jobs).is_empty());
    }
}
