//! What a stand-in reads (#585): the text of its steps, of the commands they call, and of the job
//! keys it takes from its job, and the expressions in them. Checked case-insensitively, as GitHub
//! reads expressions and action names.

use crate::schema::{CigenConfig, Job, Step};
use regex::Regex;
use std::collections::BTreeSet;
use std::sync::LazyLock;

/// Everything the stand-in runs or takes from its job, lowercased.
pub(super) struct Reads {
    /// Its steps and the commands they call (their parameters' defaults included), as JSON.
    pub steps: String,
    /// The job keys it takes (`env`, `runs-on`, `container` and the rest) and the job's `if`.
    pub job: String,
    /// The `id`s its own steps set.
    pub own_ids: BTreeSet<String>,
}

pub(super) fn reads(config: &CigenConfig, job: &Job, steps: &[Step]) -> Reads {
    let own_ids = steps
        .iter()
        .filter_map(|step| {
            let value = serde_json::to_value(step).ok()?;
            Some(value.get("id")?.as_str()?.to_lowercase())
        })
        .collect();
    let mut texts = Vec::new();
    let mut called = BTreeSet::new();
    let mut queue: Vec<&Step> = steps.iter().collect();
    while let Some(step) = queue.pop() {
        texts.push(serde_json::to_string(step).unwrap_or_default());
        if let Some(name) = command_name(step)
            && let Some(command) = config.commands.get(name)
            && called.insert(name.to_string())
        {
            // A parameter's default fills the command's steps where the call gives no value.
            texts.push(serde_json::to_string(&command.parameters).unwrap_or_default());
            queue.extend(command.steps.iter());
        }
    }
    let mut job_text = serde_json::to_string(&job.env).unwrap_or_default();
    job_text.push_str(&job.image);
    if let Some(github) = &job.github {
        for key in crate::planning::STAND_IN_JOB_KEYS.iter().chain(&["if"]) {
            if let Some(value) = github.get(*key) {
                let text = serde_json::to_string(value).unwrap_or_default();
                // An `if` is an expression without its `${{ }}` too.
                if *key == "if" && !text.contains("${{") {
                    job_text.push_str(&format!("${{{{ {text} }}}}"));
                } else {
                    job_text.push_str(&text);
                }
            }
        }
    }
    Reads {
        steps: texts.join("\n").to_lowercase(),
        job: job_text.to_lowercase(),
        own_ids,
    }
}

/// The command a step calls: `- name` or `- name: {…}`.
fn command_name(step: &Step) -> Option<&str> {
    let Step::Custom(value) = step else {
        return None;
    };
    match value {
        serde_yaml::Value::String(name) => Some(name),
        serde_yaml::Value::Mapping(map) if map.len() == 1 => map.keys().next()?.as_str(),
        _ => None,
    }
}

/// The expressions in `text`: what's inside each `${{ }}`. Only they read contexts; a script's
/// `cat needs.txt` reads none.
fn expressions(text: &str) -> impl Iterator<Item = &str> {
    static EXPRESSION: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?s)\$\{\{(.*?)\}\}").unwrap());
    EXPRESSION
        .captures_iter(text)
        .filter_map(|captures| Some(captures.get(1)?.as_str()))
}

/// Whether an expression in `text` reads the `needs` context: `needs` as a whole word, as in
/// `needs.build`, `needs['build']` or `toJSON(needs)`.
pub(super) fn reads_needs(text: &str) -> bool {
    static NEEDS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(^|[^a-z0-9_.-])needs($|[^a-z0-9_-])").unwrap());
    expressions(text).any(|expression| NEEDS.is_match(expression))
}

/// The step ids `text` reads (`steps.<id>`) that aren't in `own`: the job's own steps, which
/// didn't run.
pub(super) fn foreign_steps(text: &str, own: &BTreeSet<String>) -> Vec<String> {
    static STEPS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(^|[^a-z0-9_.-])steps\s*(\.\s*([a-z_][a-z0-9_-]*)|\[\s*'([^']*)'\s*\])")
            .unwrap()
    });
    let mut found: Vec<String> = expressions(text)
        .flat_map(|expression| STEPS.captures_iter(expression))
        .filter_map(|captures| captures.get(3).or(captures.get(4)))
        .map(|id| id.as_str().to_string())
        .filter(|id| !own.contains(id))
        .collect();
    found.sort();
    found.dedup();
    found
}

/// Whether `text` downloads artifacts: `actions/download-artifact` at any version, or
/// `gh run download`.
pub(super) fn downloads(text: &str) -> bool {
    static DOWNLOAD: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"download-artifact|gh\s+run\s+download").unwrap());
    DOWNLOAD.is_match(text)
}

/// Whether `text` uses a local action (`uses: ./…`), whose steps cigen can't see.
pub(super) fn local_action(text: &str) -> bool {
    static LOCAL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""uses"\s*:\s*"\./"#).unwrap());
    LOCAL.is_match(text)
}
