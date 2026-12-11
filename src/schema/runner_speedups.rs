//! `runner_speedups:` at the top level, on a workflow or on a job: the machine settings cigen
//! applies first thing on a GitHub-hosted Linux runner. Each level sets only the keys it names;
//! `false` turns every speedup off, `true` turns the defaults back on.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// `runner_speedups: false`, `true`, or the speedups to change, such as `{ apt: false }` or
/// `{ docker_ram_disk: 8g }`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(untagged)]
pub enum RunnerSpeedupsSetting {
    /// Every speedup on (`true`, the defaults) or off (`false`)
    All(bool),
    /// The speedups to change; the rest come from the level above
    Each(RunnerSpeedups),
}

/// Each speedup a level changes. A key left out comes from the level above.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RunnerSpeedups {
    /// Remount `/` without online discard, so deleting files sends no TRIM to the disk. On by
    /// default
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nodiscard: Option<bool>,
    /// `git config --system checkout.workers 0` before the checkout: git writes the checkout's
    /// files with one worker per CPU. On by default
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git: Option<bool>,
    /// An `apt.conf.d` file so `apt-get update` skips translations, package list diffs,
    /// AppStream metadata and the `command-not-found` index. On by default
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub apt: Option<bool>,
    /// Restart Docker with overlay `metacopy`, so a layer that changes owners or permissions
    /// (`chown -R`) copies metadata, not files. On by default, in a job whose steps use Docker and
    /// that has no `services:` (a restart stops service containers). A job's own `docker: true`
    /// restarts it even when no step cigen can see uses Docker (a script that runs it)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub docker: Option<bool>,
    /// Move Docker's data to a RAM disk of at most this size (`tmpfs` sizes: `8g`, `50%`), with
    /// the Docker restart. Off by default: the job and Docker then share the runner's memory
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub docker_ram_disk: Option<String>,
}

/// Whether `size` is a size `tmpfs` takes, and nothing a shell would read: digits with one of
/// `k`, `m`, `g` or `%` after them (`8g`, `50%`), never zero, which `tmpfs` reads as no limit.
pub fn is_tmpfs_size(size: &str) -> bool {
    let digits = size.trim_end_matches(['k', 'm', 'g', 'K', 'M', 'G', '%']);
    !digits.is_empty()
        && size.len() - digits.len() <= 1
        && digits.chars().all(|c| c.is_ascii_digit())
        && digits.chars().any(|c| c != '0')
}

/// The speedups a job gets, after the top level, its workflow and the job itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedSpeedups {
    pub nodiscard: bool,
    pub git: bool,
    pub apt: bool,
    pub docker: bool,
    /// The RAM disk's size, or None
    pub docker_ram_disk: Option<String>,
}

impl Default for ResolvedSpeedups {
    fn default() -> Self {
        Self {
            nodiscard: true,
            git: true,
            apt: true,
            docker: true,
            docker_ram_disk: None,
        }
    }
}

impl ResolvedSpeedups {
    /// Every speedup off.
    fn off() -> Self {
        Self {
            nodiscard: false,
            git: false,
            apt: false,
            docker: false,
            docker_ram_disk: None,
        }
    }

    /// The speedups after each of `levels` in turn, from the top level down to the job.
    pub fn resolve<'a>(
        levels: impl IntoIterator<Item = Option<&'a RunnerSpeedupsSetting>>,
    ) -> Self {
        let mut out = Self::default();
        for level in levels.into_iter().flatten() {
            match level {
                RunnerSpeedupsSetting::All(true) => out = Self::default(),
                RunnerSpeedupsSetting::All(false) => out = Self::off(),
                RunnerSpeedupsSetting::Each(each) => {
                    let keys = [
                        (&mut out.nodiscard, each.nodiscard),
                        (&mut out.git, each.git),
                        (&mut out.apt, each.apt),
                        (&mut out.docker, each.docker),
                    ];
                    for (key, value) in keys {
                        if let Some(value) = value {
                            *key = value;
                        }
                    }
                    if let Some(size) = &each.docker_ram_disk {
                        out.docker_ram_disk = Some(size.clone());
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn each(yaml: &str) -> RunnerSpeedupsSetting {
        serde_yaml::from_str(yaml).unwrap()
    }

    #[test]
    fn each_level_sets_only_the_keys_it_names() {
        let top = each("{ apt: false }");
        let job = each("{ git: false }");
        let resolved = ResolvedSpeedups::resolve([Some(&top), None, Some(&job)]);
        assert_eq!(
            resolved,
            ResolvedSpeedups {
                apt: false,
                git: false,
                ..ResolvedSpeedups::default()
            }
        );
    }

    #[test]
    fn false_turns_every_speedup_off_and_a_lower_level_turns_one_back_on() {
        let top = each("false");
        let job = each("{ git: true }");
        let resolved = ResolvedSpeedups::resolve([Some(&top), Some(&job)]);
        assert_eq!(
            resolved,
            ResolvedSpeedups {
                git: true,
                ..ResolvedSpeedups::off()
            }
        );
        assert_eq!(
            ResolvedSpeedups::resolve([None]),
            ResolvedSpeedups::default()
        );
    }

    #[test]
    fn a_ram_disk_takes_a_tmpfs_size_and_never_zero() {
        for good in ["8g", "512m", "1024k", "50%", "8", "8G"] {
            assert!(is_tmpfs_size(good), "{good}");
        }
        for bad in [
            "0", "0g", "00%", "8gb", "g", "", "8g;id", "$(id)", "-1g", "8 g",
        ] {
            assert!(!is_tmpfs_size(bad), "{bad}");
        }
    }

    #[test]
    fn an_unknown_speedup_is_an_error() {
        assert!(serde_yaml::from_str::<RunnerSpeedupsSetting>("{ swap: false }").is_err());
    }
}
