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
mod same_build;
mod tag;
pub use generated::{OTHER_ARCH, use_generated_names, warnings};
use serde_yaml::{Mapping, Value};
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

/// What a job's `image` mapping holds besides the image's name: the job that builds the image
/// (`built_by`), and the registry login (`credentials`).
pub(super) struct TakenImage {
    pub built_by: Option<String>,
    pub credentials: Option<crate::modules::Credentials>,
}

/// Takes a job's `image` mapping (`{ name: <image> }` or `{ built_by: <job> }`, either with
/// `credentials`) apart before the job is parsed, leaving a string the job parses with: the name,
/// or a placeholder the build's reference replaces. `None` when `image` isn't a mapping.
pub(super) fn take(value: &mut Value) -> Option<Result<TakenImage, String>> {
    let job = value.as_mapping_mut()?;
    let Some(Value::Mapping(image)) = job.get("image").cloned() else {
        return None;
    };
    let taken = read_image(&image);
    let name = match &taken {
        Ok(TakenImage { built_by: None, .. }) => image
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default()
            .to_string(),
        _ => UNRESOLVED_TAG.to_string(),
    };
    job.insert("image".into(), Value::String(name));
    Some(taken)
}

fn read_image(image: &Mapping) -> Result<TakenImage, String> {
    if let Some(key) = image
        .keys()
        .find(|key| !matches!(key.as_str(), Some("name" | "built_by" | "credentials")))
    {
        let key = key
            .as_str()
            .map_or_else(|| format!("{key:?}"), str::to_string);
        return Err(format!(
            "`image` as a mapping takes `name` or `built_by`, and `credentials`, not `{key}`"
        ));
    }
    let text = |key: &str| match image.get(key) {
        Some(Value::String(text)) if !text.trim().is_empty() => Ok(Some(text.trim().to_string())),
        None => Ok(None),
        Some(_) => Err(format!("`image`'s `{key}` must be a non-empty string")),
    };
    let built_by = match (text("name")?, text("built_by")?) {
        (Some(_), Some(_)) => {
            return Err("`image` takes `name` or `built_by`, not both".to_string());
        }
        (None, None) => {
            return Err(
                "`image` as a mapping needs `name` (the image) or `built_by` (the job that builds it)"
                    .to_string(),
            );
        }
        (Some(_), None) => None,
        (None, built_by) => built_by,
    };
    let credentials = image
        .get("credentials")
        .map(crate::modules::services::parse_credentials)
        .transpose()
        .map_err(|error| format!("`image`'s {error}"))?;
    Ok(TakenImage {
        built_by,
        credentials,
    })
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

    // Each job's image's build job, and each job as it's written, for build jobs in two
    // workflows that push one image (#868).
    let built_by: std::collections::BTreeMap<String, String> = (taken.iter())
        .filter_map(|(id, built_by)| Some((id, built_by.as_ref().ok()?)))
        .filter_map(|(id, built_by)| Some((id.clone(), build_job(config, id, built_by)?)))
        .collect();
    let definitions = same_build::Definitions::new(config, &built_by);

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
        // Two workflows may each push it from the same build, each for its own jobs.
        let same_build = |other: &String| {
            config.jobs[other].workflow != job.workflow && definitions.same(other, id)
        };
        if !reference.contains("{hash}")
            && let Some(other) = references
                .get(&reference)
                .filter(|other| !same_build(other))
        {
            let other = other.clone();
            errors.push(error(
                path,
                format!("jobs `{other}` and `{id}` both push `{reference}`, so one would overwrite the other's image"),
                "Give each build job its own `name` or `tag`, such as one with `{arch}` or `{hash}` in it. Build jobs in two workflows may push one image only when they're the same in all but their id, and so are the jobs they need.",
            ));
            continue;
        }
        references
            .entry(reference.clone())
            .or_insert_with(|| id.clone());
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
                    "Write an image name, or `image: { name: <image> }` or `image: { built_by: <job> }`, either with `credentials: { username, password }`.",
                ));
                continue;
            }
        };
        let Some(build_id) = build_job(config, id, built_by) else {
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

/// Checks each job's image `credentials` for every provider the config generates for: the
/// password names a secret the way the provider reads one, and on GitHub the job runs in a
/// container, whose `credentials` they become (a runner label has no registry to sign in to).
pub(super) fn check_credentials(config: &CigenConfig) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    for (id, job) in &config.jobs {
        let Some(credentials) = &job.image_credentials else {
            continue;
        };
        let workflow = job.workflow.clone().unwrap_or_default();
        let config_id = job.config_id.clone().unwrap_or_else(|| id.clone());
        let path = [
            "workflows",
            &workflow,
            "jobs",
            &config_id,
            "image",
            "credentials",
        ];
        for provider in config.get_providers() {
            let problem = crate::modules::services::check_credentials(credentials, provider)
                .err()
                .map(|error| error.to_string())
                .or_else(|| {
                    (provider == "github" && !crate::schema::is_container_image(&job.image)).then(
                        || format!("`{}` is a runner, not a container image, so there's no registry to sign in to", job.image),
                    )
                });
            if let Some(problem) = problem {
                errors.push(
                    ConfigError::new(
                        ErrorCode::InvalidValue,
                        format!("job `{id}`'s image `credentials`: {problem}"),
                    )
                    .at(&path)
                    .suggest(
                        "Give `credentials: { username, password }` with a password that names a secret, on a container image."
                            .to_string(),
                    ),
                );
            }
        }
    }
    errors
}

/// The id of the job `built_by` names for job `id`: as written, or beside `id` in its directory.
fn build_job(config: &CigenConfig, id: &str, built_by: &str) -> Option<String> {
    let sibling = id
        .rsplit_once('/')
        .map(|(dir, _)| format!("{dir}/{built_by}"));
    [Some(built_by.to_string()), sibling]
        .into_iter()
        .flatten()
        .find(|candidate| config.jobs.contains_key(candidate))
}
