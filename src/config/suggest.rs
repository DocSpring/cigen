//! Turning serde's "unknown field" errors into errors that say what to write instead.

/// Keys that moved or were renamed, and where they belong now.
fn known_move(key: &str) -> Option<&'static str> {
    Some(match key {
        "requires" => "`requires` is now `needs`.",
        "source_files" => "`source_files` is now `inputs`.",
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

/// Rewrites a serde error message, adding advice when it's about an unknown key.
pub fn explain(message: &str) -> String {
    let Some(key) = unknown_field(message) else {
        return message.to_string();
    };
    if let Some(advice) = known_move(&key) {
        return format!("unknown key `{key}`: {advice}");
    }
    let expected = expected_fields(message);
    let closest = expected
        .iter()
        .map(|candidate| (strsim::jaro_winkler(&key, candidate), candidate))
        .filter(|(score, _)| *score > 0.8)
        .max_by(|a, b| a.0.total_cmp(&b.0));
    match closest {
        Some((_, candidate)) => format!("unknown key `{key}`: did you mean `{candidate}`?"),
        None if expected.is_empty() => format!("unknown key `{key}`"),
        None => format!(
            "unknown key `{key}` (valid keys: {})",
            expected
                .iter()
                .map(|k| format!("`{k}`"))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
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
        let message = "unknown field `stpes`, expected one of `steps`, `image`, `needs`";
        assert_eq!(
            explain(message),
            "unknown key `stpes`: did you mean `steps`?"
        );
    }

    #[test]
    fn points_renamed_and_provider_keys_at_their_new_home() {
        let message = "unknown field `requires`, expected one of `needs`";
        assert_eq!(
            explain(message),
            "unknown key `requires`: `requires` is now `needs`."
        );
        let message = "unknown field `resource_class`, expected one of `needs`";
        assert!(explain(message).contains("`circleci:` block"));
    }

    #[test]
    fn leaves_other_errors_alone() {
        assert_eq!(explain("invalid type: string"), "invalid type: string");
    }
}
