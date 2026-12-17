//! A job's `label_env:` (#795): the variables of its `env:` whose values only label what the job
//! makes, each with a reason in text. Their values leave the job's hash
//! (`hashing::hasher::job_json`, and the CircleCI provider's pipeline-value scan), so an entry
//! that names no variable of the job's `env:`, or gives no reason, is an error: the first would
//! label nothing, and the second would drop a value from the hash with no one vouching for it.
//! Only CircleCI reads it so far: a config that generates for GitHub Actions refuses it.

use super::code::ErrorCode;
use super::error::ConfigError;
use crate::schema::CigenConfig;

/// The key.
const KEY: &str = "label_env";

/// Every `label_env` entry that names no `env:` variable of its job, or gives no reason.
pub fn check(config: &CigenConfig) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    for (id, job) in &config.jobs {
        let workflow = job.workflow.as_deref().unwrap_or_default();
        if !job.label_env.is_empty() && config.providers.iter().any(|provider| provider == "github")
        {
            errors.push(
                ConfigError::new(
                    ErrorCode::InvalidValue,
                    format!("job `{id}` has `label_env`, which only CircleCI supports so far, and this config generates for GitHub Actions"),
                )
                .at(&["workflows", workflow, "jobs", id, KEY])
                .suggest("Remove `label_env`, or generate this config for CircleCI only."),
            );
            continue;
        }
        for (name, reason) in &job.label_env {
            let at = ["workflows", workflow, "jobs", id, KEY, name];
            if !job.env.contains_key(name) {
                errors.push(
                    ConfigError::new(
                        ErrorCode::InvalidValue,
                        format!("job `{id}`'s `label_env` names `{name}`, which its `env:` doesn't set"),
                    )
                    .at(&at)
                    .suggest(format!(
                        "Set `{name}` in the job's `env:`, or remove it from `label_env`. Only a variable the job's own `env:` sets can be a label."
                    )),
                );
            } else if !reason
                .as_str()
                .is_some_and(|reason| !reason.trim().is_empty())
            {
                errors.push(
                    ConfigError::new(
                        ErrorCode::InvalidValue,
                        format!("job `{id}`'s `label_env` gives `{name}` no reason in text"),
                    )
                    .at(&at)
                    .suggest(format!(
                        "Say why the job's work never reads the value, as in `{name}: \"the results service's build nonce; the tests never read it\"`."
                    )),
                );
            }
        }
    }
    errors
}

#[cfg(test)]
mod tests {
    fn errors(job: &str) -> String {
        let yaml = format!(
            "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      test:\n        inputs: ['src/**']\n{job}        steps:\n          - run: make\n"
        );
        match crate::config::from_str(&yaml) {
            Ok(_) => String::new(),
            Err(errors) => errors.to_string(),
        }
    }

    #[test]
    fn a_labelled_variable_with_a_reason_is_accepted() {
        let job = "        env: { NONCE: x }\n        label_env: { NONCE: the review service's build nonce }\n";
        assert_eq!(errors(job), "");
    }

    #[test]
    fn an_entry_with_no_reason_is_refused() {
        for reason in ["''", "'  '", "null", "[a]", "1"] {
            let job =
                format!("        env: {{ NONCE: x }}\n        label_env: {{ NONCE: {reason} }}\n");
            let errors = errors(&job);
            assert!(
                errors.contains("gives `NONCE` no reason"),
                "{reason}: {errors}"
            );
        }
    }

    #[test]
    fn github_refuses_it() {
        for providers in ["github", "[circleci, github]"] {
            let yaml = format!(
                "provider: {providers}\nworkflows:\n  ci:\n    jobs:\n      test:\n        inputs: ['src/**']\n        env: {{ NONCE: x }}\n        label_env: {{ NONCE: a label }}\n        steps:\n          - run: make\n"
            );
            let errors = match crate::config::from_str(&yaml) {
                Ok(_) => String::new(),
                Err(errors) => errors.to_string(),
            };
            assert!(
                errors.contains("only CircleCI supports so far"),
                "{providers}: {errors}"
            );
        }
    }

    #[test]
    fn an_entry_naming_no_env_variable_is_refused() {
        let job = "        env: { OTHER: x }\n        label_env: { NONCE: a label }\n";
        let errors = errors(job);
        assert!(
            errors.contains("names `NONCE`, which its `env:` doesn't set"),
            "{errors}"
        );
    }
}
