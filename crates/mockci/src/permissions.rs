//! The `permissions` that decide whether a job can ask for an OIDC token: GitHub gives one only
//! when the job's permissions (or, if the job sets none, the workflow's) include
//! `id-token: write`, or are `write-all`. Parsed strictly, like the rest of a workflow: a scope
//! or a level GitHub would reject is an error, never a silent "no token".

use anyhow::{Result, bail};
use serde_yaml::Value as Yaml;

/// GitHub's permission scopes and the levels each accepts, from the workflow syntax reference
/// (`permissions`). Most take `read`, `write` or `none`; a few take only two of them.
const SCOPES: &[(&str, &[&str])] = &[
    ("actions", RWN),
    ("artifact-metadata", RWN),
    ("attestations", RWN),
    ("checks", RWN),
    ("code-quality", RWN),
    ("contents", RWN),
    ("copilot-requests", &["write", "none"]),
    ("deployments", RWN),
    ("discussions", RWN),
    ("id-token", &["write", "none"]),
    ("issues", RWN),
    ("packages", RWN),
    ("pages", RWN),
    ("pull-requests", RWN),
    ("security-events", RWN),
    ("statuses", RWN),
    ("vulnerability-alerts", &["read", "none"]),
];
const RWN: &[&str] = &["read", "write", "none"];

/// Whether `permissions` grants `id-token: write`. `None` when they aren't set, so the caller
/// can fall back to the workflow's.
pub fn grants_id_token(permissions: Option<&Yaml>) -> Result<Option<bool>> {
    Ok(match permissions {
        None => None,
        Some(Yaml::String(all)) => match all.as_str() {
            "write-all" => Some(true),
            "read-all" => Some(false),
            other => {
                bail!("`permissions` must be `read-all`, `write-all` or a mapping, got `{other}`")
            }
        },
        Some(Yaml::Mapping(map)) => {
            for (scope, level) in map {
                check(scope, level)?;
            }
            Some(map.get("id-token").and_then(Yaml::as_str) == Some("write"))
        }
        Some(other) => bail!("`permissions` must be a string or a mapping, got {other:?}"),
    })
}

/// Whether `permissions` let the job's token read the Actions API (`actions: read` or
/// `write`, `read-all` or `write-all`). `None` when they aren't set: with no block anywhere,
/// mockci gives the token GitHub's permissive default, which reads it.
pub fn grants_actions_read(permissions: Option<&Yaml>) -> Result<Option<bool>> {
    Ok(match permissions {
        None => None,
        Some(Yaml::String(all)) => match all.as_str() {
            "write-all" | "read-all" => Some(true),
            other => {
                bail!("`permissions` must be `read-all`, `write-all` or a mapping, got `{other}`")
            }
        },
        Some(Yaml::Mapping(map)) => {
            for (scope, level) in map {
                check(scope, level)?;
            }
            Some(matches!(
                map.get("actions").and_then(Yaml::as_str),
                Some("read" | "write")
            ))
        }
        Some(other) => bail!("`permissions` must be a string or a mapping, got {other:?}"),
    })
}

fn check(scope: &Yaml, level: &Yaml) -> Result<()> {
    let Some(scope) = scope.as_str() else {
        bail!("a `permissions` scope must be a string, got {scope:?}");
    };
    let Some((_, levels)) = SCOPES.iter().find(|(name, _)| *name == scope) else {
        let known: Vec<&str> = SCOPES.iter().map(|(name, _)| *name).collect();
        bail!(
            "`permissions` has an unknown scope `{scope}`; GitHub's are {}. If GitHub added it, \
             add it to SCOPES in crates/mockci/src/permissions.rs",
            known.join(", ")
        );
    };
    match level.as_str() {
        Some(level) if levels.contains(&level) => Ok(()),
        _ => bail!(
            "`permissions: {scope}` must be one of {}, got {level:?}",
            levels.join(", ")
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<Option<bool>> {
        grants_id_token(Some(&serde_yaml::from_str(text).unwrap()))
    }

    #[test]
    fn only_id_token_write_or_write_all_grants_a_token() {
        assert_eq!(
            parse("id-token: write\ncontents: read").unwrap(),
            Some(true)
        );
        assert_eq!(parse("write-all").unwrap(), Some(true));
        assert_eq!(parse("id-token: none").unwrap(), Some(false));
        assert_eq!(parse("contents: write").unwrap(), Some(false));
        assert_eq!(parse("{}").unwrap(), Some(false));
        assert_eq!(parse("read-all").unwrap(), Some(false));
        assert_eq!(grants_id_token(None).unwrap(), None);
    }

    #[test]
    fn actions_read_comes_from_the_scope_or_a_blanket_level() {
        let parse = |text: &str| grants_actions_read(Some(&serde_yaml::from_str(text).unwrap()));
        assert_eq!(parse("actions: read").unwrap(), Some(true));
        assert_eq!(parse("actions: write").unwrap(), Some(true));
        assert_eq!(parse("read-all").unwrap(), Some(true));
        assert_eq!(parse("actions: none").unwrap(), Some(false));
        assert_eq!(parse("contents: read").unwrap(), Some(false));
        assert_eq!(grants_actions_read(None).unwrap(), None);
    }

    #[test]
    fn levels_and_scopes_github_rejects_are_errors() {
        let error = parse("id-token: read").unwrap_err().to_string();
        assert!(error.contains("must be one of write, none"), "{error}");
        let error = parse("id-tokens: write").unwrap_err().to_string();
        assert!(error.contains("unknown scope `id-tokens`"), "{error}");
        assert!(parse("contents: admin").is_err());
        assert!(parse("vulnerability-alerts: write").is_err());
        assert!(parse("write").is_err());
    }
}
