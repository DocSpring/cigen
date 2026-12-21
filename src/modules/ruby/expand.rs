//! The steps the ruby module adds on each provider.
//!
//! The installed gems go to `<path>/vendor/bundle`, cached under a key that names the Ruby that
//! runs (engine, version and platform), the OS release, the Bundler groups left out and the
//! lockfile, so gems with native extensions never load in another Ruby or another OS. They're
//! saved right after the install, before the job's own steps can change them, and `bundle clean`
//! first removes gems the lockfile no longer names.
//!
//! On GitHub, only `save_branch` saves (the repository's default branch unless set,
//! `modules::save_branch`), so pull requests restore its gems and never evict them from the
//! repository's 10 GB cache, and only under a trigger that runs its own ref's code
//! (`cigen::github_events`): `pull_request_target`, `issue_comment` and `workflow_run` run in the
//! default branch's cache scope but can build a pull request's code, and Bundler trusts the gems it
//! finds installed. That's why the module caches with `actions/cache` rather than setup-ruby's
//! `bundler-cache`, which saves on every ref and under every trigger but `merge_group`.
//!
//! On CircleCI, every branch shares one cache, so each branch saves under a key with its own
//! name, and restores only its own saves or `save_branch`'s: a branch can't put gems in front of
//! `save_branch`. Branches are told apart with `{{ .Branch }}`, never a pipeline value, so the
//! job can still be planned.
use super::Ruby;
use crate::modules::Expansion;
use crate::modules::in_path;
use crate::modules::steps::{
    CACHE_RESTORE, CACHE_SAVE, cache_with, restore_cache, run, save_cache, step_id, uses,
    with_condition, with_id,
};
use anyhow::{Result, bail};
use serde_yaml::Value;
use std::collections::BTreeMap;

/// `ruby/setup-ruby`, pinned in `src/actions/action.yml`.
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
        // Each file is written once, its lines grouped (ShellCheck's SC2129, #584).
        let mut configure = to_file(self.bundler_env(""), "$GITHUB_ENV");
        if self.cache {
            configure.extend(to_file(
                vec![
                    format!("echo \"ruby=$({RUBY_ID})\""),
                    format!("echo \"os=$({OS_ID})\""),
                    format!(
                        "echo \"groups=$({} | cksum | cut -d ' ' -f 1)\"",
                        self.groups()
                    ),
                ],
                "$GITHUB_OUTPUT",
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
                    self.save_branch.github_condition()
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
        let mut configure: Vec<String> = self
            .bundler_env("export ")
            .into_iter()
            .map(|line| format!("{line} >> \"$BASH_ENV\""))
            .collect();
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
            let Some(save_branch) = self.save_branch.circleci_branch() else {
                bail!(
                    "`save_branch: \"*\"` is for GitHub Actions: on CircleCI every branch already saves gems under a key of its own, and `save_branch` names the branch the others restore from; set it to a branch, such as `main`"
                );
            };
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

    /// The `echo` lines that set Bundler's variables for later steps, for `$GITHUB_ENV`, or for
    /// `$BASH_ENV` with `export` before each.
    fn bundler_env(&self, export: &str) -> Vec<String> {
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
            lines.push(format!("echo \"{export}BUNDLE_PATH={value}\""));
            lines.push(format!("echo '{export}BUNDLE_FROZEN=true'"));
        }
        for (variable, groups) in self.group_settings() {
            if !groups.is_empty() {
                lines.push(format!("echo '{export}{variable}={}'", groups.join(":")));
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

/// `lines` appended to `file`: one line with its own redirect, several in one `{ …; }` group.
fn to_file(lines: Vec<String>, file: &str) -> Vec<String> {
    match lines.len() {
        0 => lines,
        1 => vec![format!("{} >> \"{file}\"", lines[0])],
        _ => {
            let mut grouped = vec!["{".to_string()];
            grouped.extend(lines.into_iter().map(|line| format!("  {line}")));
            grouped.push(format!("}} >> \"{file}\""));
            grouped
        }
    }
}
