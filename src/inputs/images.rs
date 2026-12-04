//! The container images a job runs in or beside, each a floating pin its hash resolves to the
//! digest the tag points to now (see `crate::hashing::floating`), so a job reruns when
//! `rust:latest` moves. Runner labels (`ubuntu-latest`) aren't images. The `services` module's
//! images come from the module itself.
//!
//! An image given by a GitHub expression is filled in where cigen knows the value: the job's
//! matrix entry (`${{ matrix.image }}`, from `cigen hash --matrix`). Any other expression
//! (`${{ vars.IMAGE }}`) names a value cigen can't see, so the job runs every time. A CircleCI
//! pipeline value (`<< pipeline.parameters.image >>`) is hashed with the job's pipeline values,
//! and the reference is left as written.

use crate::hashing::floating::{FloatingPin, github_matrix_entry};
use crate::schema::{CigenConfig, Job, is_container_image};
use serde_yaml::{Mapping, Value};
use std::collections::BTreeSet;

/// The pins for `job`'s images: one per reference, sorted.
pub fn pins(config: &CigenConfig, job_id: &str, job: &Job) -> Vec<FloatingPin> {
    let mut references = BTreeSet::new();
    if is_container_image(&job.image) {
        references.insert(job.image.trim().to_string());
    }
    if let Some(github) = &job.github {
        match github.get("container") {
            Some(Value::String(image)) => {
                references.insert(image.clone());
            }
            Some(Value::Mapping(container)) => references.extend(image_of(container)),
            _ => {}
        }
        if let Some(Value::Mapping(services)) = github.get("services") {
            for service in services.values() {
                if let Value::Mapping(service) = service {
                    references.extend(image_of(service));
                }
            }
        }
    }
    if let Some(Value::Sequence(docker)) = job.circleci.as_ref().and_then(|c| c.get("docker")) {
        for image in docker {
            if let Value::Mapping(image) = image {
                references.extend(image_of(image));
            }
        }
    }
    for name in &job.services {
        if let Some(Value::Mapping(definition)) = config.services.get(name.as_str()) {
            references.extend(image_of(definition));
        }
    }
    references
        .into_iter()
        .filter_map(|reference| pin(job_id, &reference))
        .collect()
}

fn image_of(mapping: &Mapping) -> Option<String> {
    mapping
        .get("image")
        .and_then(Value::as_str)
        .map(|image| image.trim().to_string())
        .filter(|image| !image.is_empty())
}

/// The pin for one reference: resolved as written, with `${{ matrix.<key> }}` filled in from
/// the job's GitHub matrix entry, or a value used once when an expression names something cigen
/// can't see. `None` for a CircleCI pipeline value, which the job's pipeline values cover.
fn pin(job_id: &str, reference: &str) -> Option<FloatingPin> {
    if reference.contains("<<") {
        return None;
    }
    if !reference.contains("${{") {
        return Some(FloatingPin::image(reference.to_string()));
    }
    match fill_in_matrix(reference) {
        Ok(filled) => Some(FloatingPin::image(filled)),
        Err(why) => Some(FloatingPin::unhashable(format!(
            "job `{job_id}`'s image `{reference}` {why}, so cigen can't see which image it runs"
        ))),
    }
}

/// `reference` with each `${{ matrix.<key> }}` replaced by the entry's value, or why it can't be.
fn fill_in_matrix(reference: &str) -> Result<String, String> {
    let entry = github_matrix_entry();
    let mut filled = String::new();
    let mut rest = reference;
    while let Some(start) = rest.find("${{") {
        filled.push_str(&rest[..start]);
        let after = &rest[start + 3..];
        let Some(end) = after.find("}}") else {
            return Err("has an unclosed expression".to_string());
        };
        let expression = after[..end].trim();
        let Some(key) = expression.strip_prefix("matrix.").filter(|key| {
            key.chars()
                .all(|c| c.is_ascii_alphanumeric() || "_-".contains(c))
        }) else {
            return Err(format!(
                "comes from `${{{{ {expression} }}}}`, a value outside the config"
            ));
        };
        let Some(entry) = &entry else {
            return Err(format!(
                "comes from `${{{{ matrix.{key} }}}}`, and this hash has no matrix entry (`--matrix`)"
            ));
        };
        match entry.get(key) {
            Some(serde_json::Value::String(value)) => filled.push_str(value),
            Some(value @ serde_json::Value::Number(_)) => filled.push_str(&value.to_string()),
            _ => {
                return Err(format!(
                    "comes from `${{{{ matrix.{key} }}}}`, which the matrix entry doesn't hold as text"
                ));
            }
        }
        rest = &after[end + 2..];
    }
    filled.push_str(rest);
    Ok(filled)
}

#[cfg(test)]
mod tests;
