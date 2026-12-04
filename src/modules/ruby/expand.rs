//! The steps the ruby module adds on each provider.
use super::{Ruby, Version};
use crate::modules::Expansion;
use crate::modules::in_path;
use crate::modules::steps::{restore_cache, run, save_cache, uses};
use anyhow::{Result, bail};
use serde_yaml::Value;
use std::collections::BTreeMap;

/// `ruby/setup-ruby` v1.348.0.
pub const SETUP_RUBY: &str = "ruby/setup-ruby@7eaac3fe3108dfb746bef3a3c1a21344d57923c7";

/// Where the CircleCI job writes the Ruby it runs, so the gem cache's key names it. The step
/// writes `${TMPDIR:-/tmp}/cigen/ruby-version`; CircleCI reads the key's path as `/tmp`.
const RUBY_ID: &str = "/tmp/cigen/ruby-version";

impl Ruby {
    pub(super) fn github(&self) -> Result<Expansion> {
        let mut before = Vec::new();
        if !self.without.is_empty() {
            // Before setup-ruby, whose install and cache key read it, and for every later step's
            // `bundle exec`.
            before.push(run(
                "Leave out Bundler groups",
                format!(
                    "echo \"BUNDLE_WITHOUT={}\" >> \"$GITHUB_ENV\"\n",
                    self.without.join(":")
                ),
            ));
        }
        match self.version.pinned() {
            Some(version) => {
                let mut with = BTreeMap::new();
                with.insert("ruby-version".to_string(), Value::from(version));
                if self.path != "." {
                    with.insert(
                        "working-directory".to_string(),
                        Value::from(self.path.clone()),
                    );
                }
                if self.cache {
                    with.insert("bundler-cache".to_string(), Value::from(true));
                }
                before.push(uses("Set up Ruby", SETUP_RUBY, with));
            }
            None if self.cache => bail!(
                "on GitHub Actions the gem cache comes from `ruby/setup-ruby`, which installs Ruby; pin a version instead of `version: preinstalled`, or set `cache: false`"
            ),
            None => {}
        }
        // With the cache, setup-ruby runs the frozen install itself.
        if self.install && !self.cache {
            before.push(run(
                "Install gems",
                self.in_dir("BUNDLE_FROZEN=true bundle install"),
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
        let mut configure = Vec::new();
        if self.install {
            let bundle = in_path(&self.path, "vendor/bundle");
            configure.push(format!(
                "echo \"export BUNDLE_PATH=\\\"$PWD/{bundle}\\\"\" >> \"$BASH_ENV\""
            ));
            configure.push("echo 'export BUNDLE_FROZEN=true' >> \"$BASH_ENV\"".to_string());
        }
        if !self.without.is_empty() {
            configure.push(format!(
                "echo 'export BUNDLE_WITHOUT={}' >> \"$BASH_ENV\"",
                self.without.join(":")
            ));
        }
        if self.cache {
            configure.push("mkdir -p \"${TMPDIR:-/tmp}/cigen\"".to_string());
            configure.push(
                "ruby -e 'print RUBY_ENGINE, \" \", RUBY_ENGINE_VERSION, \" \", RUBY_PLATFORM' > \"${TMPDIR:-/tmp}/cigen/ruby-version\"".to_string(),
            );
        }
        let mut before = Vec::new();
        let mut after = Vec::new();
        if !configure.is_empty() {
            configure.push(String::new());
            before.push(run("Configure Bundler", configure.join("\n")));
        }
        if self.install {
            let prefix = format!("ruby-v1-{{{{ arch }}}}-{{{{ checksum \"{RUBY_ID}\" }}}}-");
            let key = format!("{prefix}{{{{ checksum \"{}\" }}}}", self.lockfile);
            if self.cache {
                before.push(restore_cache("Restore gems", vec![key.clone(), prefix]));
            }
            before.push(run("Install gems", self.in_dir("bundle install")));
            if self.cache {
                after.push(save_cache(
                    "Save gems",
                    key,
                    vec![in_path(&self.path, "vendor/bundle")],
                ));
            }
        }
        Ok(Expansion {
            before,
            after,
            ..Default::default()
        })
    }

    fn in_dir(&self, command: &str) -> String {
        if self.path == "." {
            command.to_string()
        } else {
            format!("cd {} && {command}", self.path)
        }
    }
}

/// On CircleCI, Ruby comes from the job's image: a `ruby` or `cimg/ruby` image whose tag
/// starts with the pinned version, or any image with `version: preinstalled`.
pub fn circleci_image_error(image: &str, version: &Version) -> Option<String> {
    let pinned = version.pinned()?;
    let pinned = pinned.strip_prefix("ruby-").unwrap_or(pinned);
    let image = image.split('@').next().unwrap_or(image);
    let (name, tag) = match image.rsplit_once(':') {
        Some((name, tag)) if !tag.contains('/') => (name, tag),
        _ => (image, "latest"),
    };
    let ruby_image = matches!(
        name.trim_start_matches("docker.io/"),
        "ruby" | "library/ruby" | "cimg/ruby" | "circleci/ruby"
    );
    if !ruby_image {
        return Some(format!(
            "on CircleCI, Ruby comes from the job's image, and `{image}` isn't a `ruby` or `cimg/ruby` image; use one (such as `cimg/ruby:{pinned}`), or set `version: preinstalled` to use the Ruby it has"
        ));
    }
    let numeric = !pinned.is_empty() && pinned.chars().all(|c| c.is_ascii_digit() || c == '.');
    if !numeric {
        return Some(format!(
            "on CircleCI, Ruby comes from the job's image, and cigen can't check `{image}` against Ruby `{pinned}`; pin a version number, or set `version: preinstalled`"
        ));
    }
    let matches = tag == pinned
        || tag.starts_with(&format!("{pinned}."))
        || tag.starts_with(&format!("{pinned}-"));
    (!matches).then(|| {
        format!(
            "the job's image `{image}` doesn't have Ruby `{pinned}`; change the image's tag to `{pinned}`, or the pinned version to the image's"
        )
    })
}
