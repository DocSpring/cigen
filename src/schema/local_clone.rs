//! `local_clone:` at the top level, on a workflow or on a job: on a self-hosted GitHub runner,
//! the job's checkout borrows objects from a bare mirror of the repository kept on the runner,
//! so it fetches only what the mirror lacks. Each level sets only the keys it names; `false`
//! turns it off below.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The seconds a job waits for the mirror's lock, and then for its fetch, when `timeout` isn't set.
pub const DEFAULT_TIMEOUT: u32 = 300;

/// `local_clone: false`, the folder that holds the mirrors (`/var/cache/cigen-git`), or
/// `{ path, timeout }`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(untagged)]
pub enum LocalCloneSetting {
    /// `false` turns the local clone off; `true` is refused, since it names no folder
    Off(bool),
    /// The folder on the runner that holds the mirrors, an absolute path
    Path(String),
    /// The keys to change; the rest come from the level above
    Each(LocalClone),
}

/// Each key a level changes. A key left out comes from the level above.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct LocalClone {
    /// The folder on the runner that holds the mirrors, an absolute path. Each repository's
    /// mirror is `<path>/<owner>/<repository>.git`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The seconds a job waits for another job's fetch into the mirror, and then for its own,
    /// before it checks out without the mirror. 300 by default
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout: Option<u32>,
}

/// The local clone a job gets, after the top level, its workflow and the job itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedLocalClone {
    pub path: String,
    pub timeout: u32,
}

impl ResolvedLocalClone {
    /// The local clone after each of `levels` in turn, from the top level down to the job: None
    /// when the last level that decides turns it off, or no level names a folder.
    pub fn resolve<'a>(
        levels: impl IntoIterator<Item = Option<&'a LocalCloneSetting>>,
    ) -> Option<Self> {
        let mut path: Option<String> = None;
        let mut timeout = DEFAULT_TIMEOUT;
        for level in levels.into_iter().flatten() {
            match level {
                LocalCloneSetting::Off(_) => path = None,
                LocalCloneSetting::Path(folder) => path = Some(folder.clone()),
                LocalCloneSetting::Each(each) => {
                    if let Some(folder) = &each.path {
                        path = Some(folder.clone());
                    }
                    if let Some(seconds) = each.timeout {
                        timeout = seconds;
                    }
                }
            }
        }
        path.map(|path| Self { path, timeout })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setting(yaml: &str) -> LocalCloneSetting {
        serde_yaml::from_str(yaml).unwrap()
    }

    #[test]
    fn a_folder_at_the_top_reaches_every_job_and_false_turns_it_off() {
        let top = setting("/var/cache/git");
        assert_eq!(
            ResolvedLocalClone::resolve([Some(&top), None, None]),
            Some(ResolvedLocalClone {
                path: "/var/cache/git".into(),
                timeout: DEFAULT_TIMEOUT
            })
        );
        let off = setting("false");
        assert_eq!(ResolvedLocalClone::resolve([Some(&top), Some(&off)]), None);
    }

    #[test]
    fn each_level_sets_only_the_keys_it_names() {
        let top = setting("{ path: /srv/git, timeout: 60 }");
        let job = setting("{ path: /mnt/git }");
        assert_eq!(
            ResolvedLocalClone::resolve([Some(&top), Some(&job)]),
            Some(ResolvedLocalClone {
                path: "/mnt/git".into(),
                timeout: 60
            })
        );
        let timeout_only = setting("{ timeout: 30 }");
        assert_eq!(ResolvedLocalClone::resolve([Some(&timeout_only)]), None);
    }
}
