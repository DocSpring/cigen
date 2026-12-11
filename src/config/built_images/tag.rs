//! An `image_output` tag's placeholders, and the architecture `{arch}` names.

use crate::schema::Job;
use serde_yaml::Value;

/// The architecture `{arch}` stands for: `arm64` on a CircleCI Arm resource class, else `amd64`.
pub(super) fn arch(job: &Job) -> &'static str {
    let class = job
        .circleci
        .as_ref()
        .and_then(|circleci| circleci.get("resource_class"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    if class.starts_with("arm.") {
        "arm64"
    } else {
        "amd64"
    }
}

/// The placeholders in `tag`, or why it isn't a tag cigen can fill in.
pub(super) fn placeholders(tag: &str) -> Result<Vec<String>, String> {
    let mut found = Vec::new();
    let mut rest = tag;
    while let Some(start) = rest.find(['{', '}']) {
        let literal = &rest[..start];
        if let Some(bad) = literal
            .chars()
            .find(|c| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-')))
        {
            return Err(format!("`{bad}` can't be in a tag"));
        }
        if rest[start..].starts_with('}') {
            return Err("it has a `}` with no `{`".to_string());
        }
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else {
            return Err("it has a `{` with no `}`".to_string());
        };
        found.push(after[..end].to_string());
        rest = &after[end + 1..];
    }
    if let Some(bad) = rest
        .chars()
        .find(|c| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-')))
    {
        return Err(format!("`{bad}` can't be in a tag"));
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::placeholders;

    #[test]
    fn placeholders_are_read_and_bad_tags_refused() {
        assert_eq!(
            placeholders("ci-{TAG}-{arch}").unwrap(),
            ["TAG".to_string(), "arch".to_string()]
        );
        assert!(placeholders("{hash}").is_ok());
        assert!(placeholders("a{b").is_err());
        assert!(placeholders("a}b").is_err());
        assert!(placeholders("a:b").is_err());
        assert!(placeholders("a/{hash}").is_err());
    }
}
