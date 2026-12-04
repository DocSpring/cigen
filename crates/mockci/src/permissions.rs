//! The `permissions` that decide whether a job can ask for an OIDC token: GitHub gives one only
//! when the job's permissions (or, if the job sets none, the workflow's) include
//! `id-token: write`, or are `write-all`.

use anyhow::{Result, bail};
use serde_yaml::Value as Yaml;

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
            Some(map.get("id-token").and_then(Yaml::as_str) == Some("write"))
        }
        Some(other) => bail!("`permissions` must be a string or a mapping, got {other:?}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grants(text: &str) -> Option<bool> {
        grants_id_token(Some(&serde_yaml::from_str(text).unwrap())).unwrap()
    }

    #[test]
    fn only_id_token_write_or_write_all_grants_a_token() {
        assert_eq!(grants("id-token: write\ncontents: read"), Some(true));
        assert_eq!(grants("write-all"), Some(true));
        assert_eq!(grants("id-token: read"), Some(false));
        assert_eq!(grants("contents: write"), Some(false));
        assert_eq!(grants("read-all"), Some(false));
        assert_eq!(grants_id_token(None).unwrap(), None);
    }
}
