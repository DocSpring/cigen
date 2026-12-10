//! `cigen validate`'s warning about a planned job's command input that reads a variable only the
//! job sets (#242). Under the planner the command runs in the plan (`cigen_plan` on GitHub, the
//! setup job on CircleCI), which has the workflow's environment but never the job's own `env:`,
//! its `github:` block's `env:` or its `circleci:` block's `environment:`, so it would run
//! without the value. Advice only: the command's output is what's hashed either way, so nothing
//! skips that shouldn't. A textual check of `$NAME` and `${NAME…}`.

use crate::schema::{CigenConfig, Job, SkipMode};
use serde_yaml::Mapping;
use std::collections::BTreeSet;

/// The warning's code, stable for `--format json`.
pub const CODE: &str = "command_reads_job_env";

/// One warning per planned job, command and variable, in job order.
pub fn warnings(config: &CigenConfig) -> Vec<String> {
    let mut warnings = Vec::new();
    for (id, job) in &config.jobs {
        let Ok(commands) = config.command_inputs(&job.inputs) else {
            continue;
        };
        let set_by_job = job_variables(config, job);
        if commands.is_empty() || set_by_job.is_empty() {
            continue;
        }
        for command in &commands {
            for variable in variables(&command.command) {
                if let Some(place) = set_by_job.iter().find(|(name, _)| *name == variable) {
                    warnings.push(format!(
                        "job `{id}`'s command input `{}` reads `${variable}`, which only the \
                         job's {} sets: the plan runs the command without it. Set it in the \
                         workflow's environment, or write the value into the command",
                        command.command, place.1
                    ));
                }
            }
        }
    }
    warnings
}

/// The variables a planned `job` sets that its plan doesn't have, with where each is set.
fn job_variables(config: &CigenConfig, job: &Job) -> BTreeSet<(String, &'static str)> {
    let mut set = BTreeSet::new();
    let has = |provider: &str| config.providers.iter().any(|name| name == provider);
    let workflow = job
        .workflow
        .as_deref()
        .and_then(|name| config.workflows.get(name))
        .map(|workflow| workflow.skip_mode())
        .unwrap_or_default();
    let on_github = has("github") && job.skip.unwrap_or(workflow) == SkipMode::Planner;
    // CircleCI's setup job plans every job with a skip flow.
    let on_circleci = has("circleci");
    if !(on_github || on_circleci) {
        return set;
    }
    for name in job.env.keys() {
        set.insert((name.clone(), "`env:`"));
    }
    if on_github {
        for name in keys(job.github.as_ref(), "env") {
            set.insert((name, "`github:` `env:`"));
        }
    }
    if on_circleci {
        for name in keys(job.circleci.as_ref(), "environment") {
            set.insert((name, "`circleci:` `environment:`"));
        }
    }
    set
}

fn keys(block: Option<&Mapping>, key: &str) -> Vec<String> {
    block
        .and_then(|block| block.get(key))
        .and_then(|value| value.as_mapping())
        .into_iter()
        .flatten()
        .filter_map(|(name, _)| name.as_str().map(str::to_string))
        .collect()
}

/// The variable names `text` expands as `$NAME` or `${NAME…}`, in order, each once.
pub(super) fn variables(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(offset) = text[at..].find('$') {
        let mut start = at + offset + 1;
        if bytes.get(start) == Some(&b'{') {
            start += 1;
        }
        let end = text[start..]
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .map_or(text.len(), |length| start + length);
        let name = &text[start..end];
        if name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && !found.iter().any(|seen: &String| seen == name)
        {
            found.push(name.to_string());
        }
        at = end.max(at + offset + 1);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::{variables, warnings};

    #[test]
    fn variables_are_read_from_dollar_forms() {
        assert_eq!(
            variables("cat \"$FILE\" ${DIR:-x}/a $1 $$ ${#LEN} $FILE"),
            ["FILE", "DIR"]
        );
        assert!(variables("date -u +%F").is_empty());
    }

    fn config(skip: &str, job: &str) -> crate::schema::CigenConfig {
        let yaml = format!(
            "provider: github\nworkflows:\n  ci:\n{skip}    jobs:\n      test:\n{job}        \
             inputs: ['src/**', {{ command: 'cat \"$VALUE_FILE\"' }}]\n        steps:\n          \
             - run: echo ok\n"
        );
        crate::config::from_str(&yaml).unwrap()
    }

    #[test]
    fn a_planned_job_whose_command_reads_its_own_env_is_warned_about() {
        let env = "        env:\n          VALUE_FILE: v\n";
        let warned = warnings(&config("    skip: planner\n", env));
        assert_eq!(warned.len(), 1, "{warned:?}");
        assert!(warned[0].contains("job `test`"), "{warned:?}");
        assert!(warned[0].contains("`$VALUE_FILE`"), "{warned:?}");
        assert!(warned[0].contains("job's `env:`"), "{warned:?}");
        let github = "        github:\n          env:\n            VALUE_FILE: v\n";
        let warned = warnings(&config("    skip: planner\n", github));
        assert!(warned[0].contains("`github:` `env:`"), "{warned:?}");
        // In the job, the hash step has the job's environment.
        assert!(warnings(&config("", env)).is_empty());
        // A variable the job doesn't set isn't the job's to give.
        assert!(warnings(&config("    skip: planner\n", "")).is_empty());
    }
}
