//! Turning serde's "unknown field" errors into errors that say what to write instead.

/// Keys that moved or were renamed, and where they belong now.
fn known_move(key: &str) -> Option<&'static str> {
    Some(match key {
        "requires" => "`requires` is now `needs`.",
        "vouch" => {
            "`vouch` is now `trust_inputs`, which goes on the step cigen refuses (a reason beside its `run:` or `uses:`), or on a job for a refusal of one of the job's own keys (a mapping from the key to a reason); `strict_inputs: false` here sets refused steps aside instead."
        }
        "source_files" => "`source_files` is now `inputs`.",
        "packages" => "`packages` is now `modules`, such as `modules: [rust]`.",
        "source_file_groups" => "`source_file_groups` is now `input_groups`.",
        "environment" => {
            "use `env` for environment variables; a GitHub deployment environment goes in a `github:` block."
        }
        "providers" => "use `provider: github` or `provider: [github, circleci]`.",
        "skip_if" | "trigger" => "it was never implemented; `inputs` decides when a job skips.",
        "runner" | "runs-on" => "set the runner or container image with `image:`.",
        "resource_class" | "parallelism" | "type" | "parameters" | "orbs" | "setup" => {
            "it's CircleCI-only: move it into a `circleci:` block."
        }
        "on" | "permissions" | "concurrency" | "strategy" | "timeout-minutes" | "if"
        | "continue-on-error" | "outputs" | "defaults" | "name" | "run-name" => {
            "it's GitHub Actions-only: move it into a `github:` block."
        }
        "docker_build" | "architectures" | "resource_classes" | "vars" | "caches"
        | "output_path" | "dynamic" | "project" => {
            "cigen doesn't implement it. Remove it, or put provider config in a `github:` or `circleci:` block."
        }
        _ => return None,
    })
}

/// Splits a serde error message into what's wrong and, for an unknown key, what to write
/// instead. Also returns the unknown key, if it was one.
pub fn explain(message: &str) -> Explained {
    let Some(key) = unknown_field(message) else {
        return Explained {
            message: message.to_string(),
            suggestion: None,
            key: None,
        };
    };
    let expected = expected_fields(message);
    // A key written with `-` where this place spells it with `_` (`runs-on` under `planner:`)
    // means that key, whatever the key means elsewhere.
    let snake = key.replace('-', "_");
    let respelt = expected
        .iter()
        .find(|field| **field == snake && snake != key)
        .map(|field| format!("did you mean `{field}`?"));
    let suggestion = respelt
        .or_else(|| known_move(&key).map(str::to_string))
        .or_else(|| {
            let candidates: Vec<&str> = expected.iter().map(String::as_str).collect();
            match closest(&key, &candidates) {
                Some(candidate) => Some(format!("did you mean `{candidate}`?")),
                None if expected.is_empty() => None,
                None => Some(format!(
                    "valid keys here: {}",
                    expected
                        .iter()
                        .map(|k| format!("`{k}`"))
                        .collect::<Vec<_>>()
                        .join(", ")
                )),
            }
        });
    Explained {
        message: format!("unknown key `{key}`"),
        suggestion,
        key: Some(key),
    }
}

/// A serde error, explained.
pub struct Explained {
    pub message: String,
    pub suggestion: Option<String>,
    /// The unknown key the error is about
    pub key: Option<String>,
}

/// The candidate closest to `word`, if one is close enough to be a likely typo.
pub fn closest<'a>(word: &str, candidates: &[&'a str]) -> Option<&'a str> {
    candidates
        .iter()
        .map(|candidate| (strsim::jaro_winkler(word, candidate), *candidate))
        .filter(|(score, _)| *score > 0.8)
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, candidate)| candidate)
}

fn unknown_field(message: &str) -> Option<String> {
    let rest = message.split("unknown field `").nth(1)?;
    Some(rest.split('`').next()?.to_string())
}

fn expected_fields(message: &str) -> Vec<String> {
    let Some(list) = message
        .split("expected one of ")
        .nth(1)
        .or_else(|| message.split("expected ").nth(1))
    else {
        return Vec::new();
    };
    list.split('`')
        .enumerate()
        .filter(|(index, _)| index % 2 == 1)
        .map(|(_, field)| field.to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::explain;

    #[test]
    fn suggests_the_closest_key() {
        let explained = explain("unknown field `stpes`, expected one of `steps`, `image`, `needs`");
        assert_eq!(explained.message, "unknown key `stpes`");
        assert_eq!(explained.key.as_deref(), Some("stpes"));
        assert_eq!(
            explained.suggestion.as_deref(),
            Some("did you mean `steps`?")
        );
    }

    #[test]
    fn points_renamed_and_provider_keys_at_their_new_home() {
        let explained = explain("unknown field `requires`, expected one of `needs`");
        assert_eq!(
            explained.suggestion.as_deref(),
            Some("`requires` is now `needs`.")
        );
        let explained = explain("unknown field `resource_class`, expected one of `needs`");
        assert!(explained.suggestion.unwrap().contains("`circleci:` block"));
    }

    #[test]
    fn leaves_other_errors_alone() {
        let explained = explain("invalid type: string");
        assert_eq!(explained.message, "invalid type: string");
        assert!(explained.suggestion.is_none() && explained.key.is_none());
    }
}
