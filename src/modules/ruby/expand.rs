//! The steps the ruby module adds on each provider.
//!
//! The installed gems go to `<path>/vendor/bundle`, cached under a key that names the Ruby that
//! runs (engine, version and platform), the OS release, the Bundler groups left out and the
//! lockfile, so gems with native extensions never load in another Ruby or another OS. They're
//! saved right after the install, before the job's own steps can change them, and `bundle clean`
//! first removes gems the lockfile no longer names.
//!
//! On GitHub, only a trigger that runs its own ref's code saves (`cigen::github_events`):
//! `pull_request_target`, `issue_comment` and `workflow_run` run in the default branch's cache
//! scope but can build a pull request's code, and Bundler trusts the gems it finds installed.
//! That's why the module caches with `actions/cache` rather than setup-ruby's `bundler-cache`,
//! which saves under every trigger but `merge_group`.
//!
//! On CircleCI, every branch shares one cache, so each branch saves under a key with its own
//! name, and restores only its own saves or `save_branch`'s: a branch can't put gems in front of
//! `save_branch`. Branches are told apart with `{{ .Branch }}`, never a pipeline value, so the
//! job can still be planned.
use super::{Ruby, Version};
use crate::github_events::recording_event;
use crate::modules::Expansion;
use crate::modules::in_path;
use crate::modules::steps::{
    CACHE_RESTORE, CACHE_SAVE, cache_with, restore_cache, run, save_cache, step_id, uses,
    with_condition, with_id,
};
use crate::modules::versions::is_exact;
use anyhow::{Result, bail};
use serde_yaml::Value;
use std::collections::BTreeMap;

/// `ruby/setup-ruby` v1.348.0.
pub const SETUP_RUBY: &str = crate::actions::SETUP_RUBY;

/// Prints the Ruby that runs, as the cache key names it.
const RUBY_ID: &str =
    "ruby -e 'print RUBY_ENGINE, \"-\", RUBY_ENGINE_VERSION, \"-\", RUBY_PLATFORM'";
/// Prints a checksum of the OS release, which native extensions are built against.
const OS_ID: &str = "cat /etc/os-release 2>/dev/null | cksum | cut -d ' ' -f 1";

/// Where under `/tmp` the CircleCI steps keep what the gem cache's key checksums: the Ruby
/// engine, version and platform, the OS release and Bundler's settings, under the module's
/// `path`.
const RUBY_STATE: &str = "/cigen/ruby";
impl Ruby {
    pub(super) fn github(&self) -> Result<Expansion> {
        let mut before = Vec::new();
        if self.version.pinned().is_some() {
            let mut with = BTreeMap::new();
            // A version file in `path` is read by setup-ruby itself, so a change to it takes
            // effect without regenerating the workflow.
            if !self.version.file_in(&self.path)
                && let Some(version) = self.version.pinned()
            {
                with.insert("ruby-version".to_string(), Value::from(version));
            }
            if self.path != "." {
                with.insert(
                    "working-directory".to_string(),
                    Value::from(self.path.clone()),
                );
            }
            before.push(uses("Set up Ruby", SETUP_RUBY, with));
        }
        let id = step_id("ruby", &self.path);
        let mut configure = self.bundler_env("$GITHUB_ENV", "");
        if self.cache {
            configure.push(format!("echo \"ruby=$({RUBY_ID})\" >> \"$GITHUB_OUTPUT\""));
            configure.push(format!("echo \"os=$({OS_ID})\" >> \"$GITHUB_OUTPUT\""));
            configure.push(format!(
                "echo \"groups=$({} | cksum | cut -d ' ' -f 1)\" >> \"$GITHUB_OUTPUT\"",
                self.groups()
            ));
        }
        if !configure.is_empty() {
            configure.push(String::new());
            before.push(with_id(run("Configure Bundler", configure.join("\n")), &id));
        }
        if !self.install {
            return Ok(Expansion {
                before,
                ..Default::default()
            });
        }
        let bundle = in_path(&self.path, "vendor/bundle");
        let prefix = format!(
            "ruby-v2-${{{{ runner.os }}}}-${{{{ runner.arch }}}}-${{{{ steps.{id}.outputs.os }}}}-${{{{ steps.{id}.outputs.ruby }}}}-${{{{ steps.{id}.outputs.groups }}}}-"
        );
        let key = format!("{prefix}${{{{ hashFiles('{}') }}}}", self.lockfile);
        let restore = step_id("ruby_gems", &self.path);
        if self.cache {
            before.push(with_id(
                uses(
                    "Restore gems",
                    CACHE_RESTORE,
                    cache_with(&bundle, key.clone(), Some(prefix)),
                ),
                &restore,
            ));
        }
        before.push(run("Install gems", self.in_dir(&self.install_command())));
        if self.cache {
            before.push(with_condition(
                uses("Save gems", CACHE_SAVE, cache_with(&bundle, key, None)),
                &format!(
                    "{} && steps.{restore}.outputs.cache-hit != 'true'",
                    recording_event()
                ),
            ));
        }
        Ok(Expansion {
            before,
            ..Default::default()
        })
    }

    pub(super) fn circleci(&self) -> Result<Expansion> {
        if let Some(error) = &self.circleci_image_error {
            bail!("{error}");
        }
        let mut configure = self.bundler_env("$BASH_ENV", "export ");
        // Out of the checkout, as the provider's own state is (`/tmp/cigen`, #378): a step that
        // walks the checkout (an untracked-files check, `git status --ignored`) never sees it.
        // The key's `checksum` takes an absolute path, `/tmp/...`, which no variable changes, so
        // the step writes to `/tmp` too, never to `$TMPDIR`: a macOS executor sets `TMPDIR`
        // elsewhere, and the key would read a missing file and stop telling Rubies apart. Only
        // mockci sets `MOCKCI_TMP`, to the job's own `/tmp`.
        let under = match self.path.as_str() {
            "." => String::new(),
            path => format!("/{path}"),
        };
        let ruby_dir = format!("${{MOCKCI_TMP:-/tmp}}{RUBY_STATE}{under}");
        let ruby_file = format!("/tmp{RUBY_STATE}{under}/ruby-key");
        if self.cache {
            configure.push(format!("mkdir -p \"{ruby_dir}\""));
            configure.push(format!(
                "{{ {RUBY_ID}; echo; {OS_ID}; {}; }} > \"{ruby_dir}/ruby-key\"",
                self.groups()
            ));
        }
        let mut before = Vec::new();
        if !configure.is_empty() {
            configure.push(String::new());
            before.push(run("Configure Bundler", configure.join("\n")));
        }
        if self.install {
            // `~` can't be in a branch name, so no other branch's key starts with another's.
            let prefix = format!("ruby-v2-{{{{ arch }}}}-{{{{ checksum \"{ruby_file}\" }}}}-");
            let lock = format!("{{{{ checksum \"{}\" }}}}", self.lockfile);
            let save_branch = &self.save_branch;
            if self.cache {
                before.push(restore_cache(
                    "Restore gems",
                    vec![
                        format!("{prefix}{{{{ .Branch }}}}~{lock}"),
                        format!("{prefix}{save_branch}~{lock}"),
                        format!("{prefix}{save_branch}~"),
                    ],
                ));
            }
            before.push(run("Install gems", self.in_dir(&self.install_command())));
            if self.cache {
                before.push(save_cache(
                    "Save gems",
                    format!("{prefix}{{{{ .Branch }}}}~{lock}"),
                    vec![in_path(&self.path, "vendor/bundle")],
                ));
            }
        }
        Ok(Expansion {
            before,
            ..Default::default()
        })
    }

    /// The lines that set Bundler's variables for later steps, through `file`: `$GITHUB_ENV`,
    /// or `$BASH_ENV` with `export` before each.
    fn bundler_env(&self, file: &str, export: &str) -> Vec<String> {
        let mut lines = Vec::new();
        if self.install {
            let bundle = in_path(&self.path, "vendor/bundle");
            // `$BASH_ENV` is sourced, so its value is quoted; `$GITHUB_ENV` takes the rest of
            // the line as the value, quotes and all.
            let value = if export.is_empty() {
                format!("$PWD/{bundle}")
            } else {
                format!("\\\"$PWD/{bundle}\\\"")
            };
            lines.push(format!(
                "echo \"{export}BUNDLE_PATH={value}\" >> \"{file}\""
            ));
            lines.push(format!("echo '{export}BUNDLE_FROZEN=true' >> \"{file}\""));
        }
        for (variable, groups) in self.group_settings() {
            if !groups.is_empty() {
                lines.push(format!(
                    "echo '{export}{variable}={}' >> \"{file}\"",
                    groups.join(":")
                ));
            }
        }
        lines
    }

    fn group_settings(&self) -> [(&'static str, &[String]); 3] {
        [
            ("BUNDLE_WITHOUT", &self.without),
            ("BUNDLE_WITH", &self.with),
            ("BUNDLE_ONLY", &self.only),
        ]
    }

    /// A shell command that prints the Bundler groups the install will use, for the cache key:
    /// each setting the module makes, else the job's own (its `env:` or the workflow's), and
    /// Bundler's local config (`.bundle/config` in `path`, or `$BUNDLE_APP_CONFIG`), whose group
    /// settings come before the environment's. So a cache built for one set of groups never
    /// restores into another.
    pub(super) fn groups(&self) -> String {
        let parts: Vec<String> = self
            .group_settings()
            .iter()
            .map(|(variable, groups)| {
                if groups.is_empty() {
                    format!("{variable}=${{{variable}:-}}")
                } else {
                    format!("{variable}={}", groups.join(":"))
                }
            })
            .collect();
        // Bundler finds a relative `BUNDLE_APP_CONFIG` from the app's root, which is `path`.
        format!(
            "{{ printf '%s\\n' \"{}\"; (cd {} && cat \"${{BUNDLE_APP_CONFIG:-.bundle}}/config\") 2>/dev/null || true; }}",
            parts.join(" "),
            self.path
        )
    }

    fn install_command(&self) -> String {
        if self.cache {
            "bundle install && bundle clean".to_string()
        } else {
            "bundle install".to_string()
        }
    }

    fn in_dir(&self, command: &str) -> String {
        if self.path == "." {
            command.to_string()
        } else {
            format!("cd {} && {command}", self.path)
        }
    }
}

/// On CircleCI, Ruby comes from the job's image: a `ruby` or `cimg/ruby` image whose tag is an
/// exact Ruby version (`3.4.1`, `3.4.1-browsers`) within the pin, or any image with
/// `version: preinstalled`. A tag like `3.4` moves to each new patch release under the same
/// text, and only the text is hashed, so it would skip a job on a Ruby it never ran on. An image
/// pinned by digest can't move, so its tag needs only to match the pin.
pub fn circleci_image_error(image: &str, version: &Version) -> Option<String> {
    let pinned = version.pinned()?;
    let pinned = pinned.strip_prefix("ruby-").unwrap_or(pinned);
    if image.trim().is_empty() {
        return Some(
            "on CircleCI, Ruby comes from the job's image, and the job has none; set `image:` to a `cimg/ruby` image with an exact version (such as `cimg/ruby:3.4.1`), or to another image with `version: preinstalled`".to_string(),
        );
    }
    let (image, digest) = match image.split_once('@') {
        Some((image, _)) => (image, true),
        None => (image, false),
    };
    let (name, tag) = match image.rsplit_once(':') {
        Some((name, tag)) if !tag.contains('/') => (name, tag),
        _ => (image, "latest"),
    };
    let exact = |name: &str| {
        if is_exact(pinned) {
            format!("`{name}:{pinned}`")
        } else {
            format!("`{name}:{pinned}.<patch>`, with the newest `{pinned}` release")
        }
    };
    let ruby_image = matches!(
        name.trim_start_matches("docker.io/"),
        "ruby" | "library/ruby" | "cimg/ruby" | "circleci/ruby"
    );
    if !ruby_image {
        return Some(format!(
            "on CircleCI, Ruby comes from the job's image, and `{image}` isn't a `ruby` or `cimg/ruby` image; use one, such as {}, or set `version: preinstalled` to use the Ruby it has",
            exact("cimg/ruby")
        ));
    }
    let numeric = !pinned.is_empty() && pinned.chars().all(|c| c.is_ascii_digit() || c == '.');
    if !numeric {
        return Some(format!(
            "on CircleCI, Ruby comes from the job's image, and cigen can't check `{image}` against Ruby `{pinned}`; pin a version number, or set `version: preinstalled`"
        ));
    }
    let tag_version = tag.split('-').next().unwrap_or(tag);
    let within = tag_version == pinned || tag_version.starts_with(&format!("{pinned}."));
    if !within {
        return Some(format!(
            "the job's image `{image}` doesn't have Ruby `{pinned}`; use {}, or pin the image's version",
            exact(name)
        ));
    }
    if !digest && !is_exact(tag_version) {
        return Some(format!(
            "the job's image `{image}` names Ruby `{tag_version}`, a tag that moves to each new patch release while the job's hash stays the same, so cigen would skip the job on a Ruby it never ran on; use an exact version, such as {}",
            exact(name)
        ));
    }
    None
}
