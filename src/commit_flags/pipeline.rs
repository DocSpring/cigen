//! Which jobs a pipeline leaves out for its kind (#827): a job's `triggers:` name the pipelines of
//! its workflow it runs in, and the setup job leaves it out of every other one, as it leaves out
//! a job whose commit flag isn't set. Leaving a job out isn't skipping it: it isn't in the
//! continued config, so it records no pass and runs no stand-in, and the gate doesn't wait for
//! it.
//!
//! The pipeline is read as CircleCI's setup job knows it, matching how the workflow's own
//! `triggers:` are rendered there (`config::triggers`): a scheduled pipeline by its schedule (by
//! name when the project's integration gives one), a tag pipeline by its tag, and any other by
//! its branch, which `pushes` patterns select. `pull_requests` takes every branch, since a
//! CircleCI pipeline knows nothing of a pull request, and `manual` a pipeline started with the
//! workflow's `run_<workflow>` parameter.

use crate::schema::{CigenConfig, JobTriggers, PullRequests};
use cigen_filterpattern::Patterns;
use std::collections::BTreeSet;

/// What started a pipeline.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Pipeline {
    /// The branch it builds; empty for a tag pipeline.
    pub branch: String,
    /// The tag it builds; empty for any other.
    pub tag: String,
    /// `Some` for a scheduled pipeline: the schedule's name, or empty when the project's
    /// integration doesn't give it (every scheduled pipeline runs every job a schedule names).
    pub schedule: Option<String>,
    /// The workflows the pipeline was started by hand for (`run_<workflow>` set).
    pub manual: BTreeSet<String>,
}

/// What a pipeline's kind decides.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Decision {
    /// Every job with `triggers:`, by the name it's generated as.
    pub limited: BTreeSet<String>,
    /// Those the pipeline leaves out.
    pub off: BTreeSet<String>,
}

/// Decides for `pipeline`. `config` must have its jobs expanded (one per instance, as
/// generated), so the names are those the generated config uses. `None` when the pipeline isn't
/// known: every limited job is left out, since nothing says it may run.
pub fn decide(config: &CigenConfig, pipeline: Option<&Pipeline>) -> Decision {
    let mut decision = Decision::default();
    for (name, job) in &config.jobs {
        let Some(triggers) = &job.triggers else {
            continue;
        };
        decision.limited.insert(name.clone());
        let workflow = job.workflow.as_deref().unwrap_or_default();
        if !pipeline.is_some_and(|pipeline| runs_in(triggers, workflow, pipeline)) {
            decision.off.insert(name.clone());
        }
    }
    decision
}

/// Whether a job with `triggers` in `workflow` runs in `pipeline`. A pattern that doesn't parse
/// takes nothing (generation refuses one before it gets here).
pub fn runs_in(triggers: &JobTriggers, workflow: &str, pipeline: &Pipeline) -> bool {
    let takes = |patterns: &Option<Vec<String>>, name: &str| {
        patterns.as_ref().is_some_and(|patterns| {
            Patterns::parse(patterns.iter().map(String::as_str))
                .is_ok_and(|patterns| patterns.is_match(name))
        })
    };
    if let Some(schedule) = &pipeline.schedule {
        return !triggers.schedules.is_empty()
            && (schedule.is_empty() || triggers.schedules.contains(schedule));
    }
    if !pipeline.tag.is_empty() {
        return takes(&triggers.tags, &pipeline.tag);
    }
    takes(&triggers.pushes, &pipeline.branch)
        || matches!(
            triggers.pull_requests,
            Some(PullRequests::Any(true) | PullRequests::Bases(_))
        )
        || (triggers.manual && pipeline.manual.contains(workflow))
}

#[cfg(test)]
mod tests {
    use super::{Pipeline, runs_in};
    use crate::schema::{JobTriggers, PullRequests};

    fn branch(name: &str) -> Pipeline {
        Pipeline {
            branch: name.into(),
            ..Pipeline::default()
        }
    }

    fn scheduled(name: &str) -> Pipeline {
        Pipeline {
            branch: "main".into(),
            schedule: Some(name.into()),
            ..Pipeline::default()
        }
    }

    #[test]
    fn a_job_runs_only_in_the_pipelines_its_triggers_name() {
        let feature_branches = JobTriggers {
            pushes: Some(vec!["**".into(), "!main".into()]),
            ..JobTriggers::default()
        };
        assert!(runs_in(&feature_branches, "ci", &branch("fix/typo")));
        assert!(!runs_in(&feature_branches, "ci", &branch("main")));
        assert!(!runs_in(&feature_branches, "ci", &scheduled("nightly")));
        assert!(!runs_in(&feature_branches, "ci", &scheduled("")));
        let tagged = Pipeline {
            tag: "v1.0.0".into(),
            ..Pipeline::default()
        };
        assert!(!runs_in(&feature_branches, "ci", &tagged));

        let nightly = JobTriggers {
            schedules: vec!["nightly".into()],
            ..JobTriggers::default()
        };
        assert!(runs_in(&nightly, "ci", &scheduled("nightly")));
        assert!(!runs_in(&nightly, "ci", &scheduled("weekly")));
        // Without a name, every scheduled pipeline runs the jobs a schedule names.
        assert!(runs_in(&nightly, "ci", &scheduled("")));
        assert!(!runs_in(&nightly, "ci", &branch("main")));

        let releases = JobTriggers {
            tags: Some(vec!["v*".into()]),
            ..JobTriggers::default()
        };
        assert!(runs_in(&releases, "ci", &tagged));
        assert!(!runs_in(&releases, "ci", &branch("v1")));

        let reviews = JobTriggers {
            pull_requests: Some(PullRequests::Bases(vec!["main".into()])),
            ..JobTriggers::default()
        };
        assert!(runs_in(&reviews, "ci", &branch("anything")));
        assert!(!runs_in(&reviews, "ci", &scheduled("nightly")));

        let by_hand = JobTriggers {
            manual: true,
            ..JobTriggers::default()
        };
        let mut started = branch("main");
        assert!(!runs_in(&by_hand, "ci", &started));
        started.manual.insert("ci".into());
        assert!(runs_in(&by_hand, "ci", &started));
        assert!(!runs_in(&by_hand, "other", &started));
    }
}
