//! Checks a job's `needs` and `after`. An entry names a job (every instance of a matrix job) or
//! one instance of a matrix job, by the name it's generated as (`build-amd64`). In a matrix job,
//! an entry may read the job's own entry (`build-${{ matrix.arch }}`), so each instance waits
//! for its pair; each instance's name must then name a job or an instance.

use std::collections::{BTreeMap, BTreeSet};

use crate::config::suggest::closest;
use crate::config::{ConfigError, ErrorCode};
use crate::orchestrator::job_instances;

use super::config::CigenConfig;

#[derive(Clone, Copy, PartialEq)]
enum List {
    Needs,
    After,
}

impl List {
    fn key(self) -> &'static str {
        match self {
            List::Needs => "needs",
            List::After => "after",
        }
    }

    /// `job` and `name` as an error message says them: "`test` needs `build`".
    fn says(self, job: &str, name: &str) -> String {
        match self {
            List::Needs => format!("`{job}` needs `{name}`"),
            List::After => format!("`{job}` has `{name}` in its `after`"),
        }
    }

    fn entries(self, job: &super::job::Job) -> &[String] {
        match self {
            List::Needs => &job.needs,
            List::After => &job.after,
        }
    }
}

/// The names a need can take: each job's id, and each matrix instance's name with its job id.
struct Names<'a> {
    config: &'a CigenConfig,
    broken: &'a BTreeSet<String>,
    instances: BTreeMap<String, String>,
}

impl Names<'_> {
    fn known(&self, name: &str) -> bool {
        self.config.jobs.contains_key(name)
            || self.broken.contains(name)
            || self.instances.contains_key(name)
    }

    /// What to suggest for a name that isn't known: the closest job or instance, with the
    /// instances of its job when it's an instance.
    fn suggestion(&self, name: &str) -> String {
        let all: Vec<&str> = self
            .config
            .jobs
            .keys()
            .chain(self.instances.keys())
            .map(String::as_str)
            .collect();
        let Some(close) = closest(name, &all) else {
            let ids: Vec<&str> = self.config.jobs.keys().map(String::as_str).collect();
            return format!("Job ids: {}.", ids.join(", "));
        };
        match self.instances.get(close) {
            Some(job) => {
                let siblings: Vec<&str> = self
                    .instances
                    .iter()
                    .filter(|(_, owner)| *owner == job)
                    .map(|(instance, _)| instance.as_str())
                    .collect();
                format!(
                    "did you mean `{close}`? The instances of `{job}` are {}.",
                    siblings.join(", ")
                )
            }
            None => format!("did you mean `{close}`?"),
        }
    }
}

/// Every problem with the jobs' `needs` and `after`. `broken` names jobs that exist but failed
/// to parse, so naming one isn't reported again.
pub(super) fn validate(config: &CigenConfig, broken: &BTreeSet<String>) -> Vec<ConfigError> {
    let mut instances = BTreeMap::new();
    for job_id in config.jobs.keys() {
        // A job whose instances can't be made is reported where they're made.
        for instance in job_instances(config, job_id).unwrap_or_default() {
            if instance.instance_id != *job_id {
                instances.insert(instance.instance_id, job_id.clone());
            }
        }
    }
    let names = Names {
        config,
        broken,
        instances,
    };
    let mut errors = Vec::new();
    for list in [List::Needs, List::After] {
        for job_id in config.jobs.keys() {
            check(&names, job_id, list, &mut errors);
        }
    }
    errors
}

fn check(names: &Names, job_id: &str, list: List, errors: &mut Vec<ConfigError>) {
    let config = names.config;
    let job = &config.jobs[job_id];
    let workflow = job.workflow.as_deref().unwrap_or_default();
    let key = list.key();
    let at = ["workflows", workflow, "jobs", job_id, key];
    for (position, name) in list.entries(job).iter().enumerate() {
        if name == job_id {
            let message = match list {
                List::Needs => format!("job `{job_id}` needs itself"),
                List::After => format!("job `{job_id}` has itself in its `after`"),
            };
            errors.push(
                ConfigError::new(ErrorCode::NeedsItself, message)
                    .at(&at)
                    .suggest(format!("Remove `{job_id}` from its `{key}`.")),
            );
        } else if list == List::After && job.needs.contains(name) {
            errors.push(
                ConfigError::new(
                    ErrorCode::NeedsAndAfter,
                    format!("job `{job_id}` has `{name}` in both its `needs` and its `after`"),
                )
                .at(&at)
                .suggest(format!(
                    "Keep `{name}` in `needs` if `{job_id}` uses anything it produces, otherwise in `after` only."
                )),
            );
        } else if name.contains("${{") {
            check_per_instance(names, job_id, list, position, name, errors);
        } else if !names.known(name) {
            errors.push(
                ConfigError::new(
                    ErrorCode::UnknownNeed,
                    format!("job {}, which isn't a job", list.says(job_id, name)),
                )
                .at(&at)
                .suggest(names.suggestion(name)),
            );
        }
    }
}

/// An entry that reads the job's matrix: each instance's name for it must be known.
fn check_per_instance(
    names: &Names,
    job_id: &str,
    list: List,
    position: usize,
    name: &str,
    errors: &mut Vec<ConfigError>,
) {
    let job = &names.config.jobs[job_id];
    let workflow = job.workflow.as_deref().unwrap_or_default();
    let key = list.key();
    let at = ["workflows", workflow, "jobs", job_id, key];
    if job.matrix.is_none() {
        errors.push(
            ConfigError::new(
                ErrorCode::UnknownNeed,
                format!("job {}, but `{job_id}` has no `matrix:` to fill it in", list.says(job_id, name)),
            )
            .at(&at)
            .suggest(format!(
                "Name a job or one instance of a matrix job in `{key}`, or give `{job_id}` a `matrix:`."
            )),
        );
        return;
    }
    // A job whose instances can't be made is reported where they're made.
    for instance in job_instances(names.config, job_id).unwrap_or_default() {
        let Some(resolved) = list.entries(&instance.job).get(position) else {
            continue;
        };
        if !names.known(resolved) {
            errors.push(
                ConfigError::new(
                    ErrorCode::UnknownNeed,
                    format!(
                        "{}, which isn't a job or an instance of one (from `{name}`)",
                        list.says(&instance.instance_id, resolved)
                    ),
                )
                .at(&at)
                .suggest(names.suggestion(resolved)),
            );
        }
    }
}
