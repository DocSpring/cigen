//! `cigen plan --circleci-fill-images`: fills in the tags of images built in the workflow
//! (`image_output`, `image: { built_by }`) in the config the setup job continues with, planned or
//! not (`skip_cache`, a scheduled or tag pipeline, a failed plan). Each build job's reference
//! ([`TEMPLATE_VAR`]) takes its hash and its named command inputs' outputs from the plan's hash
//! directory; each job that runs in the image gets it as its image, and the build job as
//! `$CIGEN_IMAGE`. A value it can't fill in is an error, so the setup job fails: continuing would
//! pull a tag nobody pushed, or push one the consumers don't read.

use anyhow::{Context, Result, bail};
use cigen::config::built_images::{
    BUILT_BY_VAR, IMAGE_VAR, INPUTS_VAR, TEMPLATE_VAR, UNRESOLVED_TAG, input_id,
};
use cigen::hashing::command::Handed;
use serde_yaml::Value;
use std::collections::BTreeMap;
use std::path::Path;

/// Fills in `config`'s built images' tags in place. Fails when one can't be, so the setup job
/// fails rather than continue with a tag nobody pushed.
pub fn fill_images(config: &Path, hash_dir: Option<&Path>) -> Result<()> {
    let text =
        std::fs::read_to_string(config).with_context(|| format!("reading {}", config.display()))?;
    let filled = fill(&text, hash_dir).with_context(|| {
        format!(
            "cigen plan can't fill in the tags of the images built in the workflow, so no job may run in them ({})",
            config.display()
        )
    })?;
    if let Some(filled) = filled {
        std::fs::write(config, filled).with_context(|| format!("writing {}", config.display()))?;
        println!("cigen plan: filled in the tags of the images built in the workflow");
    }
    Ok(())
}

/// `text` with every built image's tag filled in from `hash_dir`, as JSON (which is YAML, and
/// quotes every string); `None` when no job builds an image, and the text stays as it is.
pub(crate) fn fill(text: &str, hash_dir: Option<&Path>) -> Result<Option<String>> {
    let mut root: Value = serde_yaml::from_str(text).context("parsing the config")?;
    root.apply_merge().context("applying `<<` merge keys")?;
    let references = references(&root, hash_dir)?;
    if references.is_empty() {
        return Ok(None);
    }
    // Rewriting writes every value as YAML 1.2 read it; a plain scalar CircleCI's YAML 1.1 reads
    // differently would change meaning.
    let ambiguous = cigen::yaml11::plain_scalars_read_differently(text)?;
    if let Some(found) = ambiguous.first() {
        bail!(
            "it has an unquoted value CircleCI's YAML 1.1 reads differently from YAML 1.2 (`{}`, line {}), so cigen can't rewrite it to fill in the image tags",
            found.value,
            found.line
        );
    }
    let Some(Value::Mapping(jobs)) = root.get_mut("jobs") else {
        return Ok(None);
    };
    for (name, job) in jobs.iter_mut() {
        let name = name.as_str().unwrap_or_default().to_string();
        if let Some(reference) = references.get(&name) {
            set_environment(job, IMAGE_VAR, reference);
        }
        let Some(build) = environment(job, BUILT_BY_VAR) else {
            continue;
        };
        let Some(reference) = references.get(&build) else {
            bail!("job `{name}` runs in the image `{build}` builds, but `{build}` builds none");
        };
        let image = job
            .get_mut("docker")
            .and_then(Value::as_sequence_mut)
            .and_then(|docker| docker.first_mut())
            .and_then(|first| first.get_mut("image"));
        match image {
            Some(Value::String(image)) if image.ends_with(&format!(":{UNRESOLVED_TAG}")) => {
                *image = reference.clone();
            }
            _ => bail!(
                "job `{name}` runs in the image `{build}` builds, but its first `docker` image isn't the one cigen generated"
            ),
        }
    }
    let text = serde_json::to_string_pretty(&root).context("writing the config")?;
    Ok(Some(format!("{text}\n")))
}

/// Each build job's reference, filled in, by job name.
fn references(root: &Value, hash_dir: Option<&Path>) -> Result<BTreeMap<String, String>> {
    let mut references = BTreeMap::new();
    let Some(Value::Mapping(jobs)) = root.get("jobs") else {
        return Ok(references);
    };
    for (name, job) in jobs {
        let Some(template) = environment(job, TEMPLATE_VAR) else {
            continue;
        };
        let name = name.as_str().unwrap_or_default();
        let Some(hash_dir) = hash_dir else {
            bail!(
                "job `{name}` builds an image, whose tag needs the jobs' hashes: pass `--hash-dir`"
            );
        };
        let mut reference = template.clone();
        if reference.contains("{hash}") {
            let hash = std::fs::read_to_string(hash_dir.join(name)).unwrap_or_default();
            let hash = hash.trim();
            if hash.len() != 64 || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
                bail!(
                    "job `{name}` builds `{template}`, but the plan has no hash for it ({}), so its tag can't be filled in",
                    if hash.is_empty() {
                        "none written"
                    } else {
                        hash
                    }
                );
            }
            reference = reference.replace("{hash}", hash);
        }
        if let Some(pairs) = environment(job, INPUTS_VAR) {
            let outputs: BTreeMap<String, Handed> = read_outputs(hash_dir, name)?
                .into_iter()
                .map(|(key, handed)| (input_id(&key), handed))
                .collect();
            for pair in pairs.split(',') {
                let (input, key) = pair
                    .split_once('=')
                    .with_context(|| format!("job `{name}`'s `{INPUTS_VAR}` holds `{pair}`"))?;
                let value = outputs
                    .get(key)
                    .and_then(|handed| handed.value.as_deref())
                    .with_context(|| {
                        let why = outputs
                            .get(key)
                            .and_then(|handed| handed.failed.clone())
                            .unwrap_or_else(|| "it gave no value".to_string());
                        format!("job `{name}` builds `{template}`, but its command input `{input}` failed in the plan ({why}), so its tag can't be filled in")
                    })?;
                // The variable's value: the output less one trailing newline.
                let value = value.strip_suffix('\n').unwrap_or(value);
                if value.is_empty()
                    || !value
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
                {
                    bail!(
                        "job `{name}` builds `{template}`, but its command input `{input}` printed `{}`, which can't be part of a tag",
                        value.escape_debug()
                    );
                }
                reference = reference.replace(&format!("{{{input}}}"), value);
            }
        }
        let tag = reference.rsplit(':').next().unwrap_or_default();
        if tag.len() > 128 || tag.contains('{') {
            bail!("job `{name}`'s image tag `{tag}` isn't a valid tag once filled in");
        }
        references.insert(name.to_string(), reference);
    }
    Ok(references)
}

fn read_outputs(hash_dir: &Path, job: &str) -> Result<BTreeMap<String, Handed>> {
    let path = hash_dir
        .join(super::channels::COMMANDS_DIR)
        .join(format!("{job}.json"));
    let text = std::fs::read_to_string(&path).with_context(|| {
        format!(
            "job `{job}` builds an image tagged with its command inputs' output, but the plan wrote none ({})",
            path.display()
        )
    })?;
    serde_json::from_str(&text).with_context(|| format!("reading {}", path.display()))
}

fn environment(job: &Value, variable: &str) -> Option<String> {
    job.get("environment")?
        .get(variable)?
        .as_str()
        .map(str::to_string)
}

fn set_environment(job: &mut Value, variable: &str, value: &str) {
    if let Some(Value::Mapping(environment)) = job.get_mut("environment") {
        environment.insert(variable.into(), Value::String(value.to_string()));
    }
}
