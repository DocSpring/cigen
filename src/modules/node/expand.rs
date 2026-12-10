//! The steps the node module adds on each provider.
use super::{Manager, Node, Version};
use crate::modules::Expansion;
use crate::modules::in_path;
use crate::modules::steps::{restore_cache, run, save_cache, uses};
use anyhow::{Result, bail};
use serde_yaml::Value;
use std::collections::BTreeMap;

/// `actions/setup-node` v7.2.0.
pub const SETUP_NODE: &str = crate::actions::SETUP_NODE;
/// `pnpm/action-setup` v6.1.1.
pub const PNPM_SETUP: &str = crate::actions::PNPM;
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
            // Before setup-node, and the cache step that asks `yarn` where its cache is.
            Manager::Yarn => {
                let mut persist = vec![
                    "echo \"$RUNNER_TEMP/corepack/bin\" >> \"$GITHUB_PATH\"".to_string(),
                    "echo COREPACK_ENABLE_DOWNLOAD_PROMPT=0 >> \"$GITHUB_ENV\"".to_string(),
                ];
                persist.extend(
                    self.yarn_default("echo COREPACK_ENABLE_AUTO_PIN=0 >> \"$GITHUB_ENV\""),
                );
                before.push(run(
                    "Enable Corepack",
                    corepack("\"$RUNNER_TEMP/corepack\"", &persist.join("\n")),
                ));
            }
        }
        let mut with = BTreeMap::new();
        // The hash step writes the release the version resolved to (a loose one's newest
        // match, an exact one itself) as an output named by the module's path: setup-node
        // installs that exact release, so the job runs on the Node its hash names, even after
        // the version changed without regenerating. The output is empty when the version
        // couldn't be resolved (that hash is used once, so the job runs), and setup-node falls
        // back to the version file, or the version as written.
        let loose = self
            .version
            .spec()
            .filter(|spec| matches!(crate::hashing::floating::node_spec(spec), Ok(Some(_))));
        let hashed = (self.hashed && self.version.spec().is_some()).then(|| {
            format!(
                "steps.compute_hash.outputs.{}",
                crate::hashing::floating::node_release_output(&self.path)
            )
        });
        match &self.version {
            Version::File {
                file,
                readable: true,
                ..
            } => match &hashed {
                // setup-node reads the file only when `node-version` is empty, and warns when it
                // gets both, so the file goes in only when the output is empty.
                Some(output) => {
                    with.insert(
                        "node-version".to_string(),
                        Value::from(format!("${{{{ {output} }}}}")),
                    );
                    with.insert(
                        "node-version-file".to_string(),
                        Value::from(format!(
                            "${{{{ {output} == '' && '{}' || '' }}}}",
                            file.replace('\'', "''")
                        )),
                    );
                }
                None => {
                    with.insert("node-version-file".to_string(), Value::from(file.clone()));
                }
            },
            // A `.tool-versions` line setup-node can't read gets the version as written.
            Version::Given { version, .. }
            | Version::Engines { range: version, .. }
            | Version::File { version, .. } => {
                let value = match &hashed {
                    Some(output) => {
                        format!("${{{{ {output} || '{}' }}}}", version.replace('\'', "''"))
                    }
                    None => version.clone(),
                };
                with.insert("node-version".to_string(), Value::from(value));
            }
            Version::Preinstalled => {}
        }
        // Where setup-node gets the version as written (no hash step, or it couldn't resolve):
        // it takes any Node in the runner's tool cache that satisfies a loose version, and
        // hosted images get new releases days or weeks late, so it must look for the newest.
        // setup-node reads a version file when the job runs, and it can hold a loose version
        // by then, so a version file always gets it: the steps then don't depend on what the
        // file says, and editing it doesn't make the generated config stale.
        if loose.is_some() || matches!(self.version, Version::File { .. }) {
            with.insert("check-latest".to_string(), Value::from(true));
        }
        // setup-node's own cache saves on every ref, so the module caches instead (`cache.rs`).
        // Off explicitly: setup-node turns it on by itself for a project whose `packageManager`
        // is npm.
        with.insert("package-manager-cache".to_string(), Value::from(false));
        before.push(uses("Set up Node", SETUP_NODE, with));
        let mut after = Vec::new();
        let mut save = None;
        if self.cache {
            let cache = self.github_cache();
            before.extend(cache.restore);
            save = Some(cache.save);
        }
        if self.install {
            before.push(run("Install dependencies", self.install_command()));
            before.extend(save);
        } else {
            // The job's own steps install, so the cache is saved after them.
            after.extend(save);
        }
        Expansion {
            before,
            after,
            ..Default::default()
        }
    }

    pub(super) fn circleci(&self) -> Result<Expansion> {
        if let Some(error) = &self.circleci_image_error {
            bail!("{error}");
        }
        if self.save_branch.circleci_branch().is_none() {
            bail!(
                "`save_branch: \"*\"` is for GitHub Actions: on CircleCI every branch already saves the download cache, under a key the lockfile names, and the node module doesn't use `save_branch` there; remove it, or set it to a branch, such as `main`"
            );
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
            env.extend(
                self.yarn_default("echo 'export COREPACK_ENABLE_AUTO_PIN=0' >> \"$BASH_ENV\""),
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

    /// For Yarn 1 pinned in `.tool-versions` rather than `packageManager`: the commands that make
    /// the pinned release Corepack's default Yarn, which it runs in a project without
    /// `packageManager`, and `auto_pin_off`, which stops Corepack writing `packageManager` into
    /// `package.json` when Yarn runs.
    fn yarn_default(&self, auto_pin_off: &str) -> Vec<String> {
        match (&self.manager.pinned_by, &self.manager.version) {
            (Some(_), Some(version)) => vec![
                auto_pin_off.to_string(),
                format!(
                    "COREPACK_ENABLE_DOWNLOAD_PROMPT=0 corepack install --global yarn@{version}"
                ),
            ],
            _ => Vec::new(),
        }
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
