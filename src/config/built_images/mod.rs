//! Images built in the workflow: a build job declares the image it pushes (`image_output: { name,
//! tag }`), and a job of the same workflow runs in it with `image: { built_by: <job> }`.
//!
//! Loading puts the build job in the `after` of each job that runs in its image: waited for and
//! hashed like a need, so the consumer's hash covers the build job's (its inputs, its command
//! inputs' output, its needs), which is what the tag is made of, while a build that passed can
//! skip when the consumer runs, which pulls the image it pushed before. The tag itself is filled in at run time: on CircleCI, the setup job's plan
//! reads the build job's hash and command outputs and writes the reference into the continued
//! config, for the consumer's image and as the build job's `$CIGEN_IMAGE`. Generation leaves the
//! plan what it needs in each job's `environment` ([`TEMPLATE_VAR`], [`BUILT_BY_VAR`]), and a
//! tag the plan never filled in ([`UNRESOLVED_TAG`]) that fails to pull rather than run an old
//! image.

use super::code::ErrorCode;
use super::error::ConfigError;
use crate::schema::{CigenConfig, Job};

mod generated;
mod tag;
pub use generated::{OTHER_ARCH, use_generated_names, warnings};
use serde_yaml::Value;
use std::collections::BTreeSet;
use tag::{arch, placeholders};

/// The build job's `environment` variable holding its image reference, with the placeholders the
/// plan fills in (`{hash}` and the command inputs' names) still in it.
pub const TEMPLATE_VAR: &str = "CIGEN_IMAGE_TEMPLATE";
/// The build job's `environment` variable mapping each command input `{NAME}` in its tag to the
/// key the plan hands that input's output under ([`input_id`]): `NAME=<id>`, comma-separated.
/// Only IDs, never the command: an `environment` value that reads like a command or a path
/// makes cigen take it for a program the steps may run, and the job could never skip.
pub const INPUTS_VAR: &str = "CIGEN_IMAGE_INPUTS";
/// The ID of a command input's key (`crate::hashing::command::key`) in [`INPUTS_VAR`]: its
/// SHA-256, in hex.
pub fn input_id(key: &str) -> String {
    use sha2::Digest;
    hex::encode(sha2::Sha256::digest(key.as_bytes()))
}
/// The consuming job's `environment` variable naming the job that builds its image.
pub const BUILT_BY_VAR: &str = "CIGEN_IMAGE_BUILT_BY";
/// The build job's variable holding the filled-in reference, for its steps to push.
pub const IMAGE_VAR: &str = "CIGEN_IMAGE";
/// The tag a consumer's image has until the plan fills it in: one no registry has, which names
/// where to look.
pub const UNRESOLVED_TAG: &str = "cigen-tag-not-filled-in-see-the-setup-job";

/// Takes `built_by` out of a job's `image: { built_by: <job> }`, leaving a string the job parses
/// with, before the job is parsed. `None` when `image` is anything else.
pub(super) fn take(value: &mut Value) -> Option<Result<String, String>> {
    let job = value.as_mapping_mut()?;
    let Some(Value::Mapping(image)) = job.get("image") else {
        return None;
    };
    let built_by = match (image.len(), image.get("built_by")) {
        (1, Some(Value::String(name))) if !name.trim().is_empty() => Ok(name.trim().to_string()),
        _ => Err(
            "`image` as a mapping takes one key, `built_by`, naming the job that builds the image"
                .to_string(),
        ),
    };
    job.insert("image".into(), Value::String(UNRESOLVED_TAG.into()));
    Some(built_by)
}

/// Checks each `image_output` and `built_by`, makes each build job a need of the jobs that run
/// in its image, and leaves the plan its markers. `taken` holds each consumer's `built_by` as
/// written, by job id.
pub(super) fn resolve(
    config: &mut CigenConfig,
    taken: &[(String, Result<String, String>)],
) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    let github = config.get_providers().contains(&"github");
    let at = |job: &Job, id: &str, key: &str| {
        vec![
            "workflows".to_string(),
            job.workflow.clone().unwrap_or_default(),
            "jobs".to_string(),
            job.config_id.clone().unwrap_or_else(|| id.to_string()),
            key.to_string(),
        ]
    };
    let error = |path: Vec<String>, message: String, suggestion: &str| {
        let path: Vec<&str> = path.iter().map(String::as_str).collect();
        ConfigError::new(ErrorCode::InvalidValue, message)
            .at(&path)
            .suggest(suggestion.to_string())
    };

    // The build jobs, checked, with the reference the plan fills in.
    let mut builds = BTreeSet::new();
    let mut references: std::collections::BTreeMap<String, String> = Default::default();
    let ids: Vec<String> = config.jobs.keys().cloned().collect();
    for id in &ids {
        let job = &config.jobs[id];
        let Some(output) = job.image_output.clone() else {
            continue;
        };
        let path = at(job, id, "image_output");
        if github {
            errors.push(error(
                path,
                format!("job `{id}` has `image_output`, which only CircleCI supports so far"),
                "Remove `image_output`, or generate for CircleCI only.",
            ));
            continue;
        }
        let name = output.name.trim();
        let last = name.rsplit('/').next().unwrap_or(name);
        if name.is_empty() || last.contains(':') || name.contains('@') || name.contains(' ') {
            errors.push(error(
                path,
                format!("job `{id}`'s `image_output` has `name: {name}`, which isn't an image name without a tag"),
                "Give the image's name alone (`example/ci`): the tag goes in `tag`.",
            ));
            continue;
        }
        if job.matrix.is_some() || job.matrix_instance.is_some() {
            errors.push(error(
                path,
                format!("job `{id}` has `image_output` and a `matrix`, so its instances would push one tag"),
                "Give each image its own build job.",
            ));
            continue;
        }
        let named: BTreeSet<String> = config
            .command_inputs(&job.inputs)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|command| command.name)
            .collect();
        let tag = output.tag.trim();
        if tag.is_empty() {
            errors.push(error(
                path,
                format!("job `{id}`'s `image_output` has an empty tag"),
                "Set `tag`, such as `{hash}`.",
            ));
            continue;
        }
        let found = match placeholders(tag) {
            Ok(found) => found,
            Err(why) => {
                errors.push(error(
                    path,
                    format!("job `{id}`'s `image_output` tag `{tag}` isn't one cigen can fill in: {why}"),
                    "A tag holds letters, digits, `_`, `.` and `-`, and the placeholders `{hash}`, `{arch}` and `{NAME}` for a command input named `NAME`.",
                ));
                continue;
            }
        };
        let unknown: Vec<&String> = found
            .iter()
            .filter(|name| *name != "hash" && *name != "arch" && !named.contains(*name))
            .collect();
        if let Some(unknown) = unknown.first() {
            errors.push(error(
                path,
                format!("job `{id}`'s `image_output` tag has `{{{unknown}}}`, which is neither `{{hash}}`, `{{arch}}` nor one of its command inputs' names"),
                "Add a command input with that `name` to the job's `inputs`, or use `{hash}`.",
            ));
            continue;
        }
        let reference = format!("{name}:{}", tag.replace("{arch}", arch(job)));
        // `{hash}` differs from job to job; without it, two build jobs could push one tag.
        if !reference.contains("{hash}")
            && let Some(other) = references.insert(reference.clone(), id.clone())
        {
            errors.push(error(
                path,
                format!("jobs `{other}` and `{id}` both push `{reference}`, so one would overwrite the other's image"),
                "Give each build job its own `name` or `tag`, such as one with `{arch}` or `{hash}` in it.",
            ));
            continue;
        }
        let keys: std::collections::BTreeMap<String, String> = config
            .command_inputs(&job.inputs)
            .unwrap_or_default()
            .iter()
            .filter_map(|command| {
                let name = command.name.clone()?;
                found
                    .contains(&name)
                    .then(|| (name, crate::hashing::command::key(command)))
            })
            .collect();
        let job = config.jobs.get_mut(id).expect("a job listed above");
        job.env.insert(TEMPLATE_VAR.to_string(), reference);
        if !keys.is_empty() {
            let pairs: Vec<String> = keys
                .iter()
                .map(|(name, key)| format!("{name}={}", input_id(key)))
                .collect();
            job.env.insert(INPUTS_VAR.to_string(), pairs.join(","));
        }
        builds.insert(id.clone());
    }

    for (id, built_by) in taken {
        let Some(job) = config.jobs.get(id) else {
            continue;
        };
        let path = at(job, id, "image");
        let built_by = match built_by {
            Ok(built_by) => built_by,
            Err(why) => {
                errors.push(error(
                    path,
                    format!("job `{id}`: {why}"),
                    "Write `image: { built_by: <job> }`, or an image name.",
                ));
                continue;
            }
        };
        let sibling = id
            .rsplit_once('/')
            .map(|(dir, _)| format!("{dir}/{built_by}"));
        let Some(build_id) = [Some(built_by.clone()), sibling]
            .into_iter()
            .flatten()
            .find(|candidate| config.jobs.contains_key(candidate))
        else {
            errors.push(error(
                path,
                format!("job `{id}` runs in the image `{built_by}` builds, but there's no job `{built_by}`"),
                "Name a job of the same workflow that has `image_output`.",
            ));
            continue;
        };
        let build = &config.jobs[&build_id];
        if build_id == *id || build.workflow != job.workflow {
            errors.push(error(
                path,
                format!("job `{id}` runs in the image `{build_id}` builds, which isn't another job of its workflow"),
                "Name another job of the same workflow that has `image_output`.",
            ));
            continue;
        }
        let Some(output) = build.image_output.clone() else {
            errors.push(error(
                path,
                format!("job `{id}` runs in the image `{build_id}` builds, but `{build_id}` has no `image_output`"),
                "Add `image_output: { name, tag }` to the build job, naming the image it pushes.",
            ));
            continue;
        };
        if !builds.contains(&build_id) {
            // Its own error is reported above.
            continue;
        }
        let job = config.jobs.get_mut(id).expect("a job listed above");
        job.image = format!("{}:{UNRESOLVED_TAG}", output.name.trim());
        job.image_built_by = Some(build_id.clone());
        job.env.insert(BUILT_BY_VAR.to_string(), build_id.clone());
        // In `after`, not `needs`: the job pulls the image from the registry, and takes nothing
        // else from the build, so the plan may skip a build that passed while the job runs. An
        // `after` job is waited for and hashed like a need, so a new tag still reruns the job.
        if !job.needs.contains(&build_id) && !job.after.contains(&build_id) {
            job.after.push(build_id);
        }
    }
    errors
}
