//! Environments' deployment branches: the "Selected branches" protection rule. A job that names
//! an environment with branch rules runs in it only when its run's ref matches one; otherwise
//! GitHub fails the job before its first step, whether or not the job creates a deployment
//! (`deployment: false`), so the environment's secrets never reach it (cigen-dev/env-branch-probe
//! runs 47611909815 and 47611909543). Tag rules, reviewers and wait timers aren't modelled.

/// GitHub's message when `git_ref` may not use `environment`, or `None` when it may. A branch is
/// matched by its name (`feature`); any other ref (`refs/pull/1/merge`) by the whole ref, which no
/// branch rule GitHub accepts matches, and the message names it that way too. A tag never
/// matches a branch rule.
pub(crate) fn refusal(environment: &str, branches: &[String], git_ref: &str) -> Option<String> {
    let allowed = git_ref
        .strip_prefix("refs/heads/")
        .is_some_and(|branch| branches.iter().any(|pattern| matches(pattern, branch)));
    if allowed {
        return None;
    }
    let shown = git_ref.strip_prefix("refs/heads/").unwrap_or(git_ref);
    Some(format!(
        "Branch \"{shown}\" is not allowed to deploy to {environment} due to environment protection rules."
    ))
}

/// GitHub's branch-rule patterns (fnmatch with `File::FNM_PATHNAME`): `*` matches any run of
/// characters but `/`, `**` any run at all, `?` one character but `/`; everything else is literal.
fn matches(pattern: &str, name: &str) -> bool {
    let pattern = pattern.as_bytes();
    let name = name.as_bytes();
    match_from(pattern, name)
}

fn match_from(pattern: &[u8], name: &[u8]) -> bool {
    match pattern {
        [] => name.is_empty(),
        [b'*', b'*', rest @ ..] => (0..=name.len()).any(|skip| match_from(rest, &name[skip..])),
        [b'*', rest @ ..] => {
            let run = name.iter().take_while(|&&byte| byte != b'/').count();
            (0..=run).any(|skip| match_from(rest, &name[skip..]))
        }
        [b'?', rest @ ..] => {
            matches!(name, [first, tail @ ..] if *first != b'/' && match_from(rest, tail))
        }
        [literal, rest @ ..] => {
            matches!(name, [first, tail @ ..] if first == literal && match_from(rest, tail))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{matches, refusal};

    #[test]
    fn patterns() {
        for (pattern, name, expected) in [
            ("main", "main", true),
            ("main", "mainline", false),
            ("release/*", "release/1.0", true),
            ("release/*", "release/1.0/hotfix", false),
            ("release/**", "release/1.0/hotfix", true),
            ("*", "feature", true),
            ("*", "user/feature", false),
            ("v?", "v1", true),
            ("v?", "v/", false),
        ] {
            assert_eq!(matches(pattern, name), expected, "{pattern} {name}");
        }
    }

    #[test]
    fn only_a_branch_ref_can_match() {
        let rules = vec!["**".to_string()];
        assert_eq!(refusal("write", &rules, "refs/heads/any/thing"), None);
        assert!(refusal("write", &rules, "refs/pull/1/merge").is_some());
        assert!(refusal("write", &rules, "refs/tags/v1").is_some());
    }
}
