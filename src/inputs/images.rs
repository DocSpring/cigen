//! The container images a job runs in or beside, each a floating pin its hash resolves to the
//! digest the tag points to now (see `crate::hashing::floating`), so a job reruns when
//! `rust:latest` moves. Runner labels (`ubuntu-latest`) aren't images. The `services` module's
//! images come from the module itself.
//!
//! An image given by a GitHub expression is filled in where cigen knows the value: the job's
//! matrix entry (`${{ matrix.image }}`, from `cigen hash --matrix`). Any other expression
//! (`${{ vars.IMAGE }}`) names a value cigen can't see, so the job runs every time. A CircleCI
//! pipeline value (`<< pipeline.parameters.pg >>`) is filled in from the values the job uses
//! (`--pipeline-value`); one the hash wasn't given runs the job every time.

use crate::hashing::floating::{FloatingPin, WrittenLogin, image_context};
use crate::schema::{CigenConfig, Job, is_container_image};
use serde_yaml::{Mapping, Value};
use std::collections::BTreeMap;

/// The pins for `job`'s images: one per reference, sorted, each with the login the job pulls it
/// with (`credentials`, or CircleCI's `auth`), for the digest lookup (#952).
pub fn pins(config: &CigenConfig, job_id: &str, job: &Job) -> Vec<FloatingPin> {
    let mut references: BTreeMap<String, Option<WrittenLogin>> = BTreeMap::new();
    let mut add = |reference: String, login: Option<WrittenLogin>| {
        let entry = references.entry(reference).or_default();
        if entry.is_none() {
            *entry = login;
        }
    };
    // An image built in the workflow (`image: { built_by }`) isn't looked up: its tag is the
    // build job's, whose hash this job's covers, since the build job is one of its needs.
    if job.image_built_by.is_none() && is_container_image(&job.image) {
        let login = job.image_credentials.as_ref().map(|login| WrittenLogin {
            username: login.username.clone(),
            password: login.password.clone(),
        });
        add(job.image.trim().to_string(), login);
    }
    if let Some(github) = &job.github {
        match github.get("container") {
            Some(Value::String(image)) => add(image.clone(), None),
            Some(Value::Mapping(container)) => image_of(container, &mut add),
            _ => {}
        }
        if let Some(Value::Mapping(services)) = github.get("services") {
            for service in services.values() {
                if let Value::Mapping(service) = service {
                    image_of(service, &mut add);
                }
            }
        }
    }
    if let Some(Value::Sequence(docker)) = job.circleci.as_ref().and_then(|c| c.get("docker")) {
        for image in docker {
            if let Value::Mapping(image) = image {
                image_of(image, &mut add);
            }
        }
    }
    for name in &job.services {
        if let Some(Value::Mapping(definition)) = config.services.get(name.as_str()) {
            image_of(definition, &mut add);
        }
    }
    references
        .into_iter()
        .map(|(reference, login)| pin(job_id, &reference).with_login(login))
        .collect()
}

/// A mapping's `image`, with its login: `credentials` (GitHub's, and cigen's own services) or
/// `auth` (CircleCI's), each a `username` and `password`.
fn image_of(mapping: &Mapping, add: &mut impl FnMut(String, Option<WrittenLogin>)) {
    let Some(image) = mapping
        .get("image")
        .and_then(Value::as_str)
        .map(|image| image.trim().to_string())
        .filter(|image| !image.is_empty())
    else {
        return;
    };
    let login = ["credentials", "auth"]
        .iter()
        .find_map(|key| mapping.get(*key).and_then(Value::as_mapping))
        .and_then(|login| {
            let field = |name: &str| login.get(name).and_then(Value::as_str).map(str::to_string);
            Some(WrittenLogin {
                username: field("username")?,
                password: field("password")?,
            })
        });
    add(image, login);
}

/// The pin for one reference: resolved as written, with `<< pipeline.<name> >>` filled in from
/// the job's pipeline values and `${{ matrix.<key> }}` from its GitHub matrix entry, or a value
/// used once when it names something cigen can't see.
pub(crate) fn pin(job_id: &str, reference: &str) -> FloatingPin {
    let context = image_context();
    let filled = fill_in_commands(reference, &context.commands)
        .and_then(|filled| fill_in_pipeline(&filled, &context.pipeline))
        .and_then(|filled| fill_in_matrix(&filled, context.github_entry.as_ref()));
    match filled {
        Ok(filled) => FloatingPin::image(filled),
        Err(why) => FloatingPin::unhashable(format!(
            "job `{job_id}`'s image `{reference}` {why}, so cigen can't see which image it runs"
        )),
    }
}

/// `reference` with each `${NAME}` (the walk writes `$NAME` so too) replaced by what the job's
/// command input `NAME` gives its steps (#806), or why it can't be. A command not run (replay
/// with fixed commands, `--no-resolve`) gives no value: the reference is left as written, and
/// the pin is as fixed as the command. `${{` is GitHub's, left for [`fill_in_matrix`].
fn fill_in_commands(
    reference: &str,
    values: &BTreeMap<String, Option<String>>,
) -> Result<String, String> {
    let mut filled = String::new();
    let mut rest = reference;
    while let Some(start) = rest.find("${") {
        filled.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        if after.starts_with('{') {
            filled.push_str("${");
            rest = after;
            continue;
        }
        let Some(end) = after.find('}') else {
            return Err("has an unclosed `${`".to_string());
        };
        let name = &after[..end];
        match values.get(name) {
            Some(Some(value)) => filled.push_str(value),
            Some(None) => return Ok(reference.to_string()),
            None => {
                return Err(format!(
                    "comes from `${{{name}}}`, which isn't one of the job's named command inputs"
                ));
            }
        }
        rest = &after[end + 1..];
    }
    filled.push_str(rest);
    Ok(filled)
}

/// `reference` with each `<< pipeline.<name> >>` replaced by the value the job uses, or why it
/// can't be: a value the hash wasn't given, or another kind of `<< >>` value.
fn fill_in_pipeline(reference: &str, values: &BTreeMap<String, String>) -> Result<String, String> {
    let mut filled = String::new();
    let mut rest = reference;
    while let Some(start) = rest.find("<<") {
        filled.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find(">>") else {
            return Err("has an unclosed `<<`".to_string());
        };
        let name = after[..end].trim();
        if !name.starts_with("pipeline.") {
            return Err(format!(
                "comes from `<< {name} >>`, a value outside the config"
            ));
        }
        let Some(value) = values.get(name) else {
            return Err(format!(
                "comes from `<< {name} >>`, and this hash wasn't given its value \
                 (`--pipeline-value`, `--uses-pipeline-value`)"
            ));
        };
        filled.push_str(value);
        rest = &after[end + 2..];
    }
    filled.push_str(rest);
    Ok(filled)
}

/// `reference` with each `${{ matrix.<key> }}` replaced by the entry's value, or why it can't be.
fn fill_in_matrix(
    reference: &str,
    entry: Option<&serde_json::Map<String, serde_json::Value>>,
) -> Result<String, String> {
    let mut filled = String::new();
    let mut rest = reference;
    while let Some(start) = rest.find("${{") {
        filled.push_str(&rest[..start]);
        let after = &rest[start + 3..];
        let Some(end) = crate::github_expr::closing(after) else {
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
        let Some(entry) = entry else {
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
