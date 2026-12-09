//! Checks and spellings of the values a service's settings take.
use anyhow::{Result, bail};
use serde_yaml::Value;

/// A tag from `version`: a string, or a whole number. `16.10` as a YAML number would be read
/// as 16.1, so a decimal must be quoted.
pub(super) fn version_tag(value: Value) -> Result<String> {
    let tag = match &value {
        Value::String(tag) => tag.clone(),
        Value::Number(number) if number.is_u64() => number.to_string(),
        Value::Number(number) => {
            bail!("`version: {number}` must be quoted (`\"{number}\"`), or YAML may change it")
        }
        _ => bail!("`version` must be a tag, such as \"17\""),
    };
    let valid = !tag.is_empty()
        && tag.len() <= 128
        && tag
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if !valid {
        if tag.contains("${{") {
            bail!(
                "`version: {tag}` isn't a value cigen knows: a version may come from the job's own `matrix:` (`${{{{ matrix.postgres }}}}`), which cigen expands, not from GitHub's `strategy.matrix` or another expression (with `cigen hash --job`, pass `--matrix`)"
            );
        }
        bail!("`version: {tag}` isn't an image tag; to pin a digest, set `image:` instead");
    }
    Ok(tag)
}

pub(super) fn service_id(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
}

pub(super) fn env_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

pub(super) fn scalar_text(value: &Value) -> String {
    serde_yaml::to_string(value)
        .unwrap_or_default()
        .trim_end()
        .to_string()
}

/// A job's `image` is a runner label (the default `ubuntu-latest`, `macos-15` or
/// `depot-ubuntu-24.04`) rather than a container image when it's empty, or isn't an expression and
/// isn't a container image as the GitHub provider reads it.
pub(super) fn is_runner_label(image: &str) -> bool {
    let image = image.trim();
    image.is_empty() || (!image.starts_with("${{") && !crate::schema::is_container_image(image))
}
