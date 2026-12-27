//! `default_branch:` (#1087): checked as a branch name git accepts.
use crate::config::code::ErrorCode;
use crate::config::error::ConfigError;
use crate::schema::CigenConfig;

/// `default_branch:` must be a branch name git accepts (`git check-ref-format --branch`), since
/// it goes into triggers, cache keys and conditions as written.
pub(super) fn check_default_branch(config: &CigenConfig) -> Vec<ConfigError> {
    let Some(branch) = &config.default_branch else {
        return Vec::new();
    };
    match branch_name_problem(branch) {
        None => Vec::new(),
        Some(why) => vec![
            ConfigError::new(
                ErrorCode::InvalidValue,
                format!("`default_branch: {branch:?}` isn't a branch name git accepts: {why}"),
            )
            .suggest("Set it to the repository's default branch as git names it, such as `main`, `master` or `dev`.")
            .at(&["default_branch"]),
        ],
    }
}

/// Why `name` isn't a valid branch name, by git's `check-ref-format` rules, or `None`.
fn branch_name_problem(name: &str) -> Option<&'static str> {
    if name.is_empty() {
        return Some("it's empty");
    }
    if name
        .chars()
        .any(|c| c.is_ascii_control() || " ~^:?*[\\".contains(c))
    {
        return Some("it has a space, a control character or one of `~^:?*[\\`");
    }
    if name.starts_with('-') {
        return Some("it starts with `-`");
    }
    if name == "@" || name.contains("@{") {
        return Some("it is `@` or has `@{`");
    }
    if name.contains("..") || name.contains("//") {
        return Some("it has `..` or `//`");
    }
    if name.starts_with('/') || name.ends_with('/') || name.ends_with('.') {
        return Some("it starts or ends with `/`, or ends with `.`");
    }
    if name
        .split('/')
        .any(|part| part.starts_with('.') || part.ends_with(".lock"))
    {
        return Some("a part of it starts with `.` or ends with `.lock`");
    }
    None
}

#[cfg(test)]
mod default_branch_tests {
    use super::branch_name_problem;

    #[test]
    fn branch_names_follow_gits_rules() {
        for good in ["main", "master", "dev", "release/2.x", "feature-a_b"] {
            assert_eq!(branch_name_problem(good), None, "{good}");
        }
        for bad in [
            "", "a b", "a..b", "a/", "/a", "a.", "-a", "@", "a@{b", "x.lock", "a/.b", "a:b",
            "a\\b", "a//b",
        ] {
            assert!(branch_name_problem(bad).is_some(), "{bad:?}");
        }
    }
}
