//! A container job's `container:`: the image from `image:`, with the other keys of the job's
//! `github: { container }`.
use cigen::plugin::protocol::JobDefinition;
use serde_yaml::Value;

/// The container a job runs in when its `image:` is a container image: that image, with the
/// other keys of its `github: { container }` (`options`, `env`, `ports`, `volumes`,
/// `credentials`), which cigen passes through. The two must name the same image if both do.
pub(super) fn merge_container(
    job: &JobDefinition,
    generated: Value,
    given: Option<&Value>,
) -> anyhow::Result<Value> {
    let conflict = |other: &str| {
        anyhow::anyhow!(
            "job `{}` has `image: {}` and `github: {{ container: {{ image: {other} }} }}`: keep one, or make them the same image",
            job.id,
            job.image
        )
    };
    match given {
        None => Ok(generated),
        Some(Value::String(image)) if *image == job.image => Ok(generated),
        Some(Value::String(image)) => Err(conflict(image)),
        Some(Value::Mapping(given)) => {
            match given.get("image") {
                Some(Value::String(image)) if *image != job.image => return Err(conflict(image)),
                Some(Value::String(_)) | None => {}
                Some(other) => return Err(conflict(&format!("{other:?}"))),
            }
            let Value::Mapping(mut merged) = generated else {
                anyhow::bail!(
                    "the generated container for job `{}` isn't a mapping",
                    job.id
                );
            };
            for (key, value) in given {
                if key.as_str() != Some("image") {
                    merged.insert(key.clone(), value.clone());
                }
            }
            Ok(Value::Mapping(merged))
        }
        Some(other) => anyhow::bail!(
            "job `{}`'s `github: {{ container }}` must be an image name or a mapping, found {other:?}",
            job.id
        ),
    }
}
