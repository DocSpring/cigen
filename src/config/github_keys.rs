//! A boolean key in a `github:` block (#788). YAML 1.1 tools such as PyYAML read and write
//! GitHub's `on` as the boolean `true`, so a config one wrote has `true:` where `on:` belongs.
//! Passed through, it left the workflow on cigen's default triggers without a word. GitHub has
//! no boolean key, so any is an error.

use super::code::ErrorCode;
use super::error::ConfigError;
use crate::schema::CigenConfig;
use serde_yaml::{Mapping, Value};

pub fn check(config: &CigenConfig) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    check_block(config.github.as_ref(), &["github"], &mut errors);
    for (name, workflow) in &config.workflows {
        check_block(
            workflow.github.as_ref(),
            &["workflows", name, "github"],
            &mut errors,
        );
    }
    for (id, job) in &config.jobs {
        let workflow = job.workflow.as_deref().unwrap_or_default();
        check_block(
            job.github.as_ref(),
            &["workflows", workflow, "jobs", id, "github"],
            &mut errors,
        );
    }
    errors
}

fn check_block(block: Option<&Mapping>, path: &[&str], errors: &mut Vec<ConfigError>) {
    for key in block.into_iter().flat_map(Mapping::keys) {
        let Value::Bool(value) = key else { continue };
        errors.push(
            ConfigError::new(
                ErrorCode::BooleanGithubKey,
                format!(
                    "`{}` has the key `{value}`, which YAML reads as a boolean, and GitHub has no such key. \
                     A YAML 1.1 tool, such as PyYAML, writes GitHub's `on:` as `true:`.",
                    path.join(".")
                ),
            )
            .at(path)
            .suggest("Write the key as `on:` (or `\"on\":`, which every YAML tool leaves alone)."),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_boolean_key_is_refused() {
        let block: Mapping =
            serde_yaml::from_str("true: {}\nfalse: {}\n\"on\": {}\nname: CI\n").unwrap();
        let mut errors = Vec::new();
        check_block(Some(&block), &["github"], &mut errors);
        assert_eq!(errors.len(), 2, "{errors:?}");
    }
}
