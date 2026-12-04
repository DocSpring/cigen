//! The steps the node module adds on each provider.
use super::{Manager, Node, Version};
use crate::modules::Expansion;
use crate::modules::in_path;
use crate::modules::steps::{restore_cache, run, save_cache, uses};
use anyhow::{Result, bail};
use serde_yaml::Value;
use std::collections::BTreeMap;

/// `actions/setup-node` v7.2.0.
pub const SETUP_NODE: &str = "actions/setup-node@8fccf151e3ba8038c300f83b40c8fd1e94f9c5ce";
/// `pnpm/action-setup` v6.1.1.
pub const PNPM_SETUP: &str = "pnpm/action-setup@73e46992e05b19abd31f2f3c20e0e7370d762115";
/// Corepack, installed with npm when the Node in use doesn't bundle it (Node 25 and later).
pub const COREPACK: &str = "corepack@0.36.0";

impl Node {
    pub(super) fn github(&self) -> Expansion {
        let mut before = Vec::new();
        match self.manager.manager {
            Manager::Npm => {}
            Manager::Pnpm => {
                let mut with = BTreeMap::new();
                if self.path != "." {
                    with.insert(
                        "package_json_file".to_string(),
                        Value::from(in_path(&self.path, "package.json")),
                    );
                }
                before.push(uses("Install pnpm", PNPM_SETUP, with));
            }
            // Before setup-node, whose Yarn cache asks `yarn` where its cache is.
            Manager::Yarn => before.push(run(
                "Enable Corepack",
                corepack(
                    "\"$RUNNER_TEMP/corepack\"",
                    "echo \"$RUNNER_TEMP/corepack/bin\" >> \"$GITHUB_PATH\"\necho COREPACK_ENABLE_DOWNLOAD_PROMPT=0 >> \"$GITHUB_ENV\"",
                ),
            )),
        }
        let mut with = BTreeMap::new();
        match &self.version {
            Version::File { file, .. } => {
                with.insert("node-version-file".to_string(), Value::from(file.clone()));
            }
            Version::Given(version) | Version::Engines { range: version, .. } => {
                with.insert("node-version".to_string(), Value::from(version.clone()));
            }
            Version::Preinstalled => {}
        }
        if self.cache {
            with.insert(
                "cache".to_string(),
                Value::from(self.manager.manager.name()),
            );
            with.insert(
                "cache-dependency-path".to_string(),
                Value::from(self.lockfile.clone()),
            );
        } else {
            with.insert("package-manager-cache".to_string(), Value::from(false));
        }
        before.push(uses("Set up Node", SETUP_NODE, with));
        if self.install {
            before.push(run("Install dependencies", self.install_command()));
        }
        Expansion {
            before,
            ..Default::default()
        }
    }

    pub(super) fn circleci(&self) -> Result<Expansion> {
        if let Some(error) = &self.circleci_image_error {
            bail!("{error}");
        }
        let mut before = Vec::new();
        let mut env =
            vec!["echo 'export COREPACK_ENABLE_DOWNLOAD_PROMPT=0' >> \"$BASH_ENV\"".to_string()];
        if self.manager.manager == Manager::Pnpm {
            // A fixed store, so `save_cache` knows where it is.
            // pnpm 11 reads only `pnpm_config_*`; earlier versions read `npm_config_*`.
            for prefix in ["npm", "pnpm"] {
                env.push(format!(
                    "echo 'export {prefix}_config_store_dir=\"$HOME/.pnpm-store\"' >> \"$BASH_ENV\""
                ));
            }
        }
        if self.manager.manager != Manager::Npm {
            env.insert(
                0,
                "echo 'export PATH=\"$HOME/.corepack/bin:$PATH\"' >> \"$BASH_ENV\"".to_string(),
            );
            before.push(run(
                "Enable Corepack",
                corepack("\"$HOME/.corepack\"", &env.join("\n")),
            ));
        }
        let mut after = Vec::new();
        if self.install {
            let paths = self.circleci_cache_paths();
            let name = self.manager.manager.name();
            let prefix = format!("node-v1-{{{{ arch }}}}-{name}-");
            let key = format!("{prefix}{{{{ checksum \"{}\" }}}}", self.lockfile);
            if self.cache {
                before.push(restore_cache(
                    &format!("Restore {name} cache"),
                    vec![key.clone(), prefix],
                ));
            }
            before.push(run("Install dependencies", self.install_command()));
            if self.cache {
                after.push(save_cache(&format!("Save {name} cache"), key, paths));
            }
        }
        Ok(Expansion {
            before,
            after,
            ..Default::default()
        })
    }

    fn install_command(&self) -> String {
        let install = match self.manager.manager {
            Manager::Npm => "npm ci",
            Manager::Pnpm => "pnpm install --frozen-lockfile",
            Manager::Yarn if self.manager.is_yarn_classic() => "yarn install --frozen-lockfile",
            Manager::Yarn => "yarn install --immutable",
        };
        if self.path == "." {
            install.to_string()
        } else {
            format!("cd {} && {install}", self.path)
        }
    }

    fn circleci_cache_paths(&self) -> Vec<String> {
        let paths: &[&str] = match self.manager.manager {
            Manager::Npm => &["~/.npm"],
            Manager::Pnpm => &["~/.pnpm-store"],
            Manager::Yarn if self.manager.is_yarn_classic() => &["~/.cache/yarn"],
            Manager::Yarn => &["~/.yarn/berry/cache"],
        };
        let mut paths: Vec<String> = paths.iter().map(|path| path.to_string()).collect();
        // Yarn 2 and 3 keep the cache in the project unless `enableGlobalCache` is on.
        if self.manager.manager == Manager::Yarn && !self.manager.is_yarn_classic() {
            paths.push(in_path(&self.path, ".yarn/cache"));
        }
        paths
    }
}

/// Installs the pinned Corepack in `<prefix>` and enables its shims in `<prefix>/bin`, then runs
/// `persist` so later steps find them. Always the pinned one: an image's bundled Corepack can be
/// too old to verify the signatures of current pnpm and Yarn releases.
fn corepack(prefix: &str, persist: &str) -> String {
    format!(
        "export PATH={prefix}/bin:$PATH\n\
         npm install --global --prefix {prefix} {COREPACK}\n\
         {prefix}/bin/corepack enable --install-directory {prefix}/bin\n\
         {persist}\n"
    )
}

/// On CircleCI, Node comes from the job's image: a `node` or `cimg/node` image whose tag is an
/// exact Node version (`22.11.0`, `22.11.0-browsers`) that the pin takes in, or any image with
/// `version: preinstalled`. A tag like `22` moves to each new release under the same text, and
/// only the text is hashed, so it would skip a job on a Node it never ran on. An image pinned
/// by digest can't move, so its tag needs only to match the pin.
pub fn circleci_image_error(image: &str, version: &Version) -> Option<String> {
    let pinned = match version {
        Version::Preinstalled => return None,
        Version::File { version, .. }
        | Version::Given(version)
        | Version::Engines { range: version, .. } => version.trim().to_string(),
    };
    let (image, digest) = match image.split_once('@') {
        Some((image, _)) => (image, true),
        None => (image, false),
    };
    let (name, tag) = match image.rsplit_once(':') {
        Some((name, tag)) if !tag.contains('/') => (name, tag),
        _ => (image, "latest"),
    };
    let bare = pinned.trim_start_matches('v');
    let exact = |name: &str| {
        if exact_version(bare) {
            format!("`{name}:{bare}`")
        } else if bare.chars().all(|c| c.is_ascii_digit() || c == '.') {
            format!(
                "`{name}:{}`, with the newest `{bare}` release",
                placeholder(bare)
            )
        } else {
            format!("`{name}:<version>`, with an exact version that `{pinned}` takes in")
        }
    };
    let node_image = matches!(
        name.trim_start_matches("docker.io/"),
        "node" | "library/node" | "cimg/node" | "circleci/node"
    );
    if !node_image {
        return Some(format!(
            "on CircleCI, Node comes from the job's image, and `{image}` isn't a `node` or `cimg/node` image; use one, such as {}, or set `version: preinstalled` to use the Node it has",
            exact("cimg/node")
        ));
    }
    let spec = match crate::hashing::floating::node_spec(&pinned) {
        Ok(Some(crate::hashing::floating::NodeSpec::Range(range))) => Some(range),
        Ok(None) => None,
        _ => {
            return Some(format!(
                "on CircleCI, Node comes from the job's image, and cigen can't check `{image}` against Node `{pinned}`; pin a version number or range, or set `version: preinstalled`"
            ));
        }
    };
    let tag_version = tag.split('-').next().unwrap_or(tag);
    let within = match &spec {
        // An exact pin: the tag must be that version.
        None => tag_version == bare,
        // A loose pin: any release it takes in. A moving tag (`22`) is checked as the version
        // it names, so `22` is within `22`, and refused below for moving.
        Some(range) => {
            tag_version == bare
                || nodejs_semver::Version::parse(tag_version)
                    .is_ok_and(|version| range.satisfies(&version))
                || placeholder_matches(tag_version, bare)
        }
    };
    if !within {
        return Some(format!(
            "the job's image `{image}` doesn't have Node `{pinned}`; use {}, or pin the image's version",
            exact(name)
        ));
    }
    if !digest && !exact_version(tag_version) {
        return Some(format!(
            "the job's image `{image}` names Node `{tag_version}`, a tag that moves to each new release while the job's hash stays the same, so cigen would skip the job on a Node it never ran on; use an exact version, such as {}",
            exact(name)
        ));
    }
    None
}

/// `22` → `22.<minor>.<patch>`, `22.11` → `22.11.<patch>`: the parts an exact tag adds.
fn placeholder(version: &str) -> String {
    match version.split('.').count() {
        1 => format!("{version}.<minor>.<patch>"),
        2 => format!("{version}.<patch>"),
        _ => version.to_string(),
    }
}

/// Whether a moving tag (`22`, `22.11`) names a line within the pin `bare` (`22`): the same
/// numbers, or more of them.
fn placeholder_matches(tag: &str, bare: &str) -> bool {
    tag.starts_with(&format!("{bare}.")) || tag == bare
}

/// `version` is `X.Y.Z`.
fn exact_version(version: &str) -> bool {
    let parts: Vec<&str> = version.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()))
}
