//! `changed_from_main:` (#836): a job that runs only on branches whose state of its inputs
//! differs from the state at their merge base with `main`. The setup job compares the job's hash
//! with the baseline a push to `main` recorded for that commit (`cigen baseline`), and leaves the
//! job out when they match. A marked job with no inputs follows the marked jobs it needs, as an
//! approval or a deploy behind a build does.
//!
//! The checks: the setup job reads baselines from CircleCI's cache only, so GitHub Actions and a
//! `pass_store` are refused. `always_run` would make the mark mean nothing. A marked job with no
//! inputs must need a marked job, or nothing decides it. A job that needs a marked job, or runs
//! in the image one builds, must be marked too, or it would wait for a job that isn't there.

use super::code::ErrorCode;
use super::error::ConfigError;
use crate::schema::CigenConfig;

pub fn check(config: &CigenConfig) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    let marked: Vec<&String> = (config.jobs.iter())
        .filter(|(_, job)| job.changed_from_main)
        .map(|(id, _)| id)
        .collect();
    let Some(first) = marked.first() else {
        return errors;
    };
    let at = |id: &str, key: &str| {
        let job = &config.jobs[id];
        let workflow = job.workflow.as_deref().unwrap_or_default().to_string();
        let name = job.config_id.clone().unwrap_or_else(|| id.to_string());
        (workflow, name, key.to_string())
    };
    let error = |id: &str, key: &str, message: String, fix: String| {
        let (workflow, name, key) = at(id, key);
        ConfigError::new(ErrorCode::InvalidChangedFromMain, message)
            .at(&["workflows", &workflow, "jobs", &name, &key])
            .suggest(fix)
    };
    if config.providers.iter().any(|provider| provider == "github") {
        errors.push(error(
            first,
            "changed_from_main",
            format!("job `{first}` has `changed_from_main`, which GitHub Actions doesn't support yet, only CircleCI does"),
            "Remove `changed_from_main` for GitHub Actions.".to_string(),
        ));
        return errors;
    }
    if config.pass_store.is_some() {
        errors.push(error(
            first,
            "changed_from_main",
            format!("job `{first}` has `changed_from_main`, whose baselines are read from CircleCI's cache, but the config keeps its passes in a `pass_store`"),
            "Remove `changed_from_main`, or the `pass_store`: a store can't hold baselines yet.".to_string(),
        ));
        return errors;
    }
    for id in &marked {
        let job = &config.jobs[*id];
        if job.always_run {
            errors.push(error(
                id,
                "always_run",
                format!("job `{id}` has `changed_from_main` and `always_run`: it would run on every branch, changed or not"),
                "Remove one of them.".to_string(),
            ));
        }
        // `after` counts: the loader folds it into `needs`, which the decision reads.
        let follows = job.needs.iter().chain(&job.after).any(|need| {
            config
                .jobs
                .get(need)
                .is_some_and(|need| need.changed_from_main)
        });
        if job.inputs.is_empty() && !follows {
            errors.push(error(
                id,
                "changed_from_main",
                format!("job `{id}` has `changed_from_main` but no inputs, and needs no job that has it, so nothing says whether its branch changed anything"),
                "Give it `inputs`, or add the build it follows to its `needs` or `after`, with `changed_from_main` on that build.".to_string(),
            ));
        }
    }
    for (id, job) in &config.jobs {
        if job.changed_from_main {
            continue;
        }
        let upstreams = (job.needs.iter().map(|need| (need, "needs")))
            .chain(job.image_built_by.iter().map(|build| (build, "image")));
        for (need, key) in upstreams {
            if !config
                .jobs
                .get(need)
                .is_some_and(|need| need.changed_from_main)
            {
                continue;
            }
            let relation = match key {
                "needs" => format!("needs `{need}`"),
                _ => format!("runs in the image `{need}` builds"),
            };
            errors.push(error(
                id,
                key,
                format!("job `{id}` {relation}, which has `changed_from_main`, but `{id}` doesn't, so on a branch that changed nothing there it would wait for a job that isn't there"),
                format!("Add `changed_from_main: true` to `{id}`, or put `{need}` in its `after` if it uses nothing `{need}` makes."),
            ));
        }
    }
    errors
}
