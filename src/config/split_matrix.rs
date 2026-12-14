//! A job under `skip: planner` that runs GitHub's own matrix on more than one OS reads `matrix`
//! in its runner, so the planner can't plan it, and every entry gets a runner on each push. The
//! loader splits such a matrix into a cigen `matrix:`, a job per entry the planner plans on its
//! own, when that changes nothing the workflow can see:
//!
//! - each part's check name is the one GitHub gave the entry (`named_entries`, probed on GitHub);
//! - the jobs that need it need every part (`needs` on a matrix job reaches every instance);
//! - nothing reads the job's `needs` context (`outputs`, `result`), its `strategy` context or a
//!   `matrix` value cigen can't fill in for each part.
//!
//! Otherwise it leaves the matrix as written, and `cigen generate` warns with the reason
//! (`planning::warnings::mixed_os_matrices`, from `CigenConfig::unsplit_matrices`). A split job
//! loses `fail-fast`: a failing part doesn't cancel the others.

use crate::orchestrator::matrix::{Entry, literals, substitute, texts};
use crate::schema::{
    CigenConfig, Job, JobMatrix, MatrixScalar, RunnerOs, SkipMode, Unsplit, is_container_image,
    named_entries, runner_oses,
};
use serde_yaml::Value;
use std::collections::BTreeMap;

/// Splits every mixed-OS GitHub matrix it can, and notes why it left the others. Returns each
/// split job as written, for [`keep_whole_where_refused`].
pub fn split(config: &mut CigenConfig) -> BTreeMap<String, Job> {
    let ids: Vec<String> = config.jobs.keys().cloned().collect();
    let mut whole = BTreeMap::new();
    for id in ids {
        match split_job(config, &id) {
            None => {}
            Some(Ok(job)) => {
                whole.insert(id.clone(), config.jobs[&id].clone());
                config.jobs.insert(id, job);
            }
            Some(Err(unsplit)) => {
                config.unsplit_matrices.insert(id, unsplit);
            }
        }
    }
    whole
}

/// `None` for a job this doesn't apply to; otherwise the split job, or why it can't be split.
fn split_job(config: &CigenConfig, id: &str) -> Option<Result<Job, Unsplit>> {
    let job = &config.jobs[id];
    let github = job.github.as_ref()?;
    let strategy = github.get("strategy")?;
    let workflow = config
        .workflows
        .get(job.workflow.as_deref().unwrap_or_default())?;
    if job.matrix.is_some() || job.skip.unwrap_or(workflow.skip_mode()) != SkipMode::Planner {
        return None;
    }
    // An expression anywhere in it leaves it out of the plan for that reason.
    if serde_yaml::to_string(strategy).ok()?.contains("${{") {
        return None;
    }
    let container = github.contains_key("container") || is_container_image(&job.image);
    let mut oses: Vec<RunnerOs> = Vec::new();
    for os in runner_oses(github.get("runs-on"), &job.image, container, Some(strategy))
        .into_iter()
        .flatten()
    {
        if !oses.contains(&os) {
            oses.push(os);
        }
    }
    if oses.len() < 2 {
        return None;
    }
    if let Some(reader) = needs_reader(config, id) {
        return Some(Err(Unsplit {
            reason: format!("`{reader}` reads its `needs` context"),
            fix: Some(format!(
                "Let `cigen_gate` stand in for a job that checks every need's result, or move `{id}` to `{reader}`'s `after` if it takes nothing from it; then cigen splits the matrix."
            )),
        }));
    }
    Some(split_entries(config, id, job, strategy).map_err(|reason| Unsplit { reason, fix: None }))
}

fn split_entries(
    config: &CigenConfig,
    id: &str,
    job: &Job,
    strategy: &Value,
) -> Result<Job, String> {
    if let Some(key) = strategy
        .as_mapping()
        .into_iter()
        .flat_map(|strategy| strategy.keys())
        .filter_map(Value::as_str)
        .find(|key| !matches!(*key, "matrix" | "fail-fast"))
    {
        return Err(format!("its `strategy` sets `{key}`"));
    }
    let github = job.github.clone().unwrap_or_default();
    if github.contains_key("outputs") {
        return Err("it has `outputs`, which one job per entry can't give".into());
    }
    let text = serde_yaml::to_string(job).unwrap_or_default();
    if text.contains("strategy.") {
        return Err("it reads the `strategy` context".into());
    }
    let named = named_entries(&strategy["matrix"]).ok_or("its matrix isn't a literal one")?;
    let mut rows = Vec::new();
    // A name with an expression is used as written, so what an entry shows doesn't matter.
    let templated = github
        .get("name")
        .and_then(Value::as_str)
        .is_some_and(|name| name.contains("${{"));
    let mut shown_keys: Option<Vec<String>> = None;
    for (entry, shown) in &named {
        rows.push(row(entry)?);
        let keys: Vec<String> = shown
            .iter()
            .filter_map(Value::as_str)
            .map(String::from)
            .collect();
        match &shown_keys {
            Some(first) if *first != keys && !templated => {
                return Err(
                    "its entries show different matrix keys in their check names, so no one `name:` gives each its own".into(),
                );
            }
            _ => shown_keys = Some(keys),
        }
    }
    // GitHub names an entry after the job's id when the job has no `name:`.
    let workflow = &config.workflows[job.workflow.as_deref().unwrap_or_default()];
    let generated = crate::orchestrator::dag::unsplit_id(id, job, workflow);
    let name = check_name(
        &generated,
        github.get("name"),
        &shown_keys.unwrap_or_default(),
    )?;

    let mut split = job.clone();
    let mut block = github;
    block.remove("strategy");
    block.insert("name".into(), Value::String(name));
    split.github = Some(block);
    split.matrix = Some(JobMatrix::Explicit(rows.clone()));
    let mut ids = Vec::new();
    for row in &rows {
        let entry = Entry::new(
            texts(row).map_err(|error| error.to_string())?,
            literals(row),
        );
        substitute(&split, &entry).map_err(|error| {
            format!("cigen can't fill in its `matrix` reads for each entry: {error:#}")
        })?;
        ids.push(instance_suffix(row));
    }
    ids.sort();
    if ids.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err("two of its entries would get the same job id".into());
    }
    Ok(split)
}

/// The entry as a cigen matrix row: text, whole numbers and `true`/`false` only, and none of the
/// keys a cigen matrix reads itself.
fn row(entry: &serde_yaml::Mapping) -> Result<BTreeMap<String, MatrixScalar>, String> {
    let mut row = BTreeMap::new();
    for (key, value) in entry {
        let key = key.as_str().ok_or("a matrix key isn't text")?;
        if matches!(key, "stage" | "job_name" | "job_name_suffix") {
            return Err(format!(
                "its matrix has a key named `{key}`, which a cigen `matrix:` reads"
            ));
        }
        let scalar = match value {
            Value::String(text) => MatrixScalar::Text(text.clone()),
            Value::Bool(flag) => MatrixScalar::Bool(*flag),
            Value::Number(number) if number.is_i64() => {
                MatrixScalar::Int(number.as_i64().unwrap_or_default())
            }
            _ => {
                return Err(format!(
                    "its matrix value for `{key}` isn't text, a whole number or true/false"
                ));
            }
        };
        row.insert(key.to_string(), scalar);
    }
    Ok(row)
}

/// The `name:` that gives each part the check name GitHub gave its entry: a name with an
/// expression as written (GitHub adds nothing to it), otherwise the name (or the job's id) with
/// the shown values, `<name> (<v1>, <v2>)`.
fn check_name(id: &str, name: Option<&Value>, shown: &[String]) -> Result<String, String> {
    let base = match name {
        None => id.to_string(),
        Some(Value::String(name)) if name.contains("${{") => return Ok(name.clone()),
        Some(Value::String(name)) => name.clone(),
        Some(_) => return Err("its `name` isn't text".into()),
    };
    if shown.is_empty() {
        return Ok(base);
    }
    let values: Vec<String> = shown
        .iter()
        .map(|key| format!("${{{{ matrix.{key} }}}}"))
        .collect();
    Ok(format!("{base} ({})", values.join(", ")))
}

/// The suffix the instance's job id gets (`orchestrator::dag`): its values, sorted, with what a
/// job id can't hold made `_` (`3.12` and `3_12` both give `3_12`).
fn instance_suffix(row: &BTreeMap<String, MatrixScalar>) -> String {
    let mut values: Vec<String> = row.values().map(MatrixScalar::text).collect();
    values.sort();
    crate::orchestrator::job_names::clean(&values.join("-"))
}

/// A job that needs `id` and reads its `needs` context, which a job per entry can't give as the
/// matrix did: by name, or every need at once (`needs[…]`, `toJSON(needs)`).
fn needs_reader(config: &CigenConfig, id: &str) -> Option<String> {
    config
        .jobs
        .iter()
        .filter(|(_, job)| job.needs.iter().any(|need| need == id))
        .find(|(_, job)| {
            let value = serde_yaml::to_value(job).unwrap_or(Value::Null);
            expressions(&value, false)
                .iter()
                .any(|expression| reads_need(&expression.to_ascii_lowercase(), id))
        })
        .map(|(reader, _)| reader.clone())
}

/// Every expression in `value`: each `${{ … }}`, and the whole of an `if:`, which GitHub reads
/// as an expression without one.
fn expressions(value: &Value, is_if: bool) -> Vec<String> {
    match value {
        Value::String(text) if is_if => vec![text.clone()],
        Value::String(text) => {
            let mut found = Vec::new();
            let mut rest = text.as_str();
            while let Some(at) = rest.find("${{") {
                let inner = &rest[at + 3..];
                let end = inner.find("}}").unwrap_or(inner.len());
                found.push(inner[..end].to_string());
                rest = &inner[end..];
            }
            found
        }
        Value::Sequence(items) => items
            .iter()
            .flat_map(|item| expressions(item, false))
            .collect(),
        Value::Mapping(map) => map
            .iter()
            .flat_map(|(key, item)| expressions(item, key.as_str() == Some("if")))
            .collect(),
        Value::Tagged(tagged) => expressions(&tagged.value, is_if),
        _ => Vec::new(),
    }
}

/// Whether `expression` (lowercased) reads the `needs` context of `id`. Any `needs` there is a
/// read (`toJSON( needs )`, `needs[…]`, `needs.*`, `needs` passed as a value) except
/// `needs.<another id>`, whitespace allowed around the dot (`needs . test-mypy` isn't `test`).
fn reads_need(expression: &str, id: &str) -> bool {
    let id = id.to_ascii_lowercase();
    let ident = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    expression.match_indices("needs").any(|(at, word)| {
        let before = expression[..at].chars().next_back();
        let after = &expression[at + word.len()..];
        if before.is_some_and(|c| ident(c) || c == '.') || after.starts_with(ident) {
            return false;
        }
        let Some(after_dot) = after.trim_start().strip_prefix('.') else {
            return true;
        };
        let name: String = after_dot
            .trim_start()
            .chars()
            .take_while(|c| ident(*c))
            .collect();
        name.is_empty() || name == id
    })
}

mod refused;
pub use refused::keep_whole_where_refused;

#[cfg(test)]
mod tests;
