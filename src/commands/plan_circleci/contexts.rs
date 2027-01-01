//! The contexts with `when:` the pipeline attaches (#1119), in the config the setup job
//! continues with. Each job's one workflow entry loses the contexts this pipeline doesn't attach.
//! Each job whose hash takes a choice gets `CIGEN_PIPELINE_CONTEXTS` in its own `environment`,
//! which its hash step reads (`cigen hash --pipeline-contexts-env`). Both come from each
//! context's one `attached` in [`Chosen`], the file the setup job's hashing read too.
//!
//! A job's `environment` takes precedence over a context's variables on CircleCI, so no context
//! can change the value the job hashes with; and `cigen generate` refuses a config that sets the
//! variable itself (`cigen::config::pipeline_contexts`).

use super::entries::{key, workflows};
use anyhow::{Context, Result, bail};
use cigen::commit_flags::contexts::Chosen;
use cigen::config::pipeline_contexts::VARIABLE;
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;

/// `text` (the config the plan continues with) with `chosen` applied, written as JSON. A job
/// `chosen` names that `text` doesn't run (`ungated.yml` leaves them out) is passed over.
pub(super) fn apply(text: &str, chosen: &Chosen) -> Result<String> {
    if chosen.jobs.is_empty() && chosen.readers.is_empty() {
        return Ok(text.to_string());
    }
    let ambiguous = cigen::yaml11::plain_scalars_read_differently(text)?;
    if let Some(found) = ambiguous.first() {
        bail!(
            "it has unquoted values that CircleCI's YAML 1.1 reads differently from YAML 1.2, such as `{}` (line {}), so it can't attach the pipeline's contexts",
            found.value,
            found.line
        );
    }
    let mut root: Value = serde_yaml::from_str(text).context("parsing the config")?;
    root.apply_merge().context("applying `<<` merge keys")?;
    let value = chosen.hashed_value();
    // Each job definition an entry that reads the choice runs, and whether each entry that runs
    // it does: every entry of one definition must agree, since the definition holds one value.
    let mut definitions: BTreeMap<String, Vec<(String, bool)>> = BTreeMap::new();
    let mut edits: Vec<(String, usize, Vec<String>)> = Vec::new();
    for (workflow, entries) in workflows(&root)? {
        for (index, entry) in entries.iter().enumerate() {
            definitions
                .entry(entry.job.clone())
                .or_default()
                .push((entry.name.clone(), chosen.readers.contains(&entry.name)));
            if let Some(job) = chosen.jobs.get(&entry.name) {
                edits.push((
                    workflow.clone(),
                    index,
                    job.removed().map(str::to_string).collect(),
                ));
            }
        }
    }
    for (workflow, index, removed) in edits {
        remove_contexts(&mut root, &workflow, index, &removed)?;
    }
    for (definition, entries) in &definitions {
        let readers: Vec<&str> = (entries.iter())
            .filter(|(_, reads)| *reads)
            .map(|(name, _)| name.as_str())
            .collect();
        if readers.is_empty() {
            continue;
        }
        if let Some((other, _)) = entries.iter().find(|(_, reads)| !reads) {
            bail!(
                "job `{definition}` runs as `{}` and as `{other}`, but only the first takes the pipeline's contexts, and the job holds one `{VARIABLE}`",
                readers[0]
            );
        }
        set_variable(&mut root, definition, &value)?;
    }
    let text = serde_json::to_string_pretty(&root).context("writing the planned config")?;
    Ok(format!("{text}\n"))
}

/// Removes `removed` from the `context` of workflow `workflow`'s entry `index`.
fn remove_contexts(
    root: &mut Value,
    workflow: &str,
    index: usize,
    removed: &[String],
) -> Result<()> {
    if removed.is_empty() {
        return Ok(());
    }
    let entry = root
        .get_mut("workflows")
        .and_then(|workflows| workflows.get_mut(workflow))
        .and_then(|workflow| workflow.get_mut("jobs"))
        .and_then(|jobs| jobs.get_mut(index))
        .and_then(Value::as_mapping_mut)
        .and_then(|single| single.values_mut().next())
        .and_then(Value::as_mapping_mut)
        .with_context(|| {
            format!("workflow `{workflow}`'s entry {index} has no settings to hold its contexts")
        })?;
    let contexts = match entry.get_mut(key("context")) {
        Some(Value::Sequence(contexts)) => contexts,
        _ => bail!(
            "workflow `{workflow}`'s entry {index} has no `context` list to remove {} from",
            removed.join(", ")
        ),
    };
    contexts.retain(|context| {
        !context
            .as_str()
            .is_some_and(|name| removed.iter().any(|r| r == name))
    });
    if contexts.is_empty() {
        entry.remove(key("context"));
    }
    Ok(())
}

/// Sets `VARIABLE` in job `definition`'s `environment`.
fn set_variable(root: &mut Value, definition: &str, value: &str) -> Result<()> {
    let job = root
        .get_mut("jobs")
        .and_then(|jobs| jobs.get_mut(definition))
        .and_then(Value::as_mapping_mut)
        .with_context(|| format!("the config has no job `{definition}` under `jobs:`"))?;
    let environment = job
        .entry(key("environment"))
        .or_insert_with(|| Value::Mapping(Mapping::new()));
    let Value::Mapping(environment) = environment else {
        bail!("job `{definition}`'s `environment` isn't a mapping");
    };
    environment.insert(key(VARIABLE), Value::String(value.to_string()));
    Ok(())
}
