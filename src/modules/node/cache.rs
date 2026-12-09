//! The node module's download cache on GitHub Actions.
//!
//! setup-node's own cache saves on every ref, pull requests included, and under every trigger,
//! and it has no input that turns saving off. So setup-node's cache stays off
//! (`package-manager-cache: false`) and the module caches the same folder with
//! `actions/cache/restore` and `actions/cache/save`: it asks the package manager where its cache
//! is, as setup-node does, restores it on every ref, and saves it only on `save_branch` under a
//! trigger that runs its own ref's code (`modules::save_branch`). Pull requests then restore
//! `save_branch`'s downloads and never evict them from the repository's 10 GB cache.
//!
//! The key names what setup-node's did: the OS, the architecture, the package manager and the
//! lockfile's hash. A miss restores the newest save with the same OS, architecture and package
//! manager, so a pull request that changes the lockfile downloads only what's new. The save
//! comes right after the install, before the job's own steps can change the cache, or after the
//! job's steps when the module doesn't install.
use super::{Manager, Node};
use crate::modules::steps::{
    CACHE_RESTORE, CACHE_SAVE, cache_with, run, step_id, uses, with_condition, with_id,
};
use crate::schema::Step;

/// The steps that find and restore the cache, and the step that saves it.
pub(super) struct GithubCache {
    pub restore: Vec<Step>,
    pub save: Step,
}

impl Node {
    pub(super) fn github_cache(&self) -> GithubCache {
        let name = self.manager.manager.name();
        let dir_id = step_id("node_cache_dir", &self.path);
        let restore_id = step_id("node_cache", &self.path);
        let find = match self.path.as_str() {
            "." => self.cache_dir_command().to_string(),
            path => format!("cd {path} && {}", self.cache_dir_command()),
        };
        let find = format!(
            "dir=$({find})\n\
             if [ -z \"$dir\" ]; then\n  \
               echo \"{name} didn't say where its cache is\" >&2\n  \
               exit 1\n\
             fi\n\
             echo \"dir=$dir\" >> \"$GITHUB_OUTPUT\"\n"
        );
        let dir = format!("${{{{ steps.{dir_id}.outputs.dir }}}}");
        let prefix = format!("node-v1-${{{{ runner.os }}}}-${{{{ runner.arch }}}}-{name}-");
        let key = format!(
            "{prefix}${{{{ hashFiles('{}') }}}}",
            self.lockfile.replace('\'', "''")
        );
        let restore = vec![
            with_id(run(&format!("Find the {name} cache"), find), &dir_id),
            with_id(
                uses(
                    &format!("Restore the {name} cache"),
                    CACHE_RESTORE,
                    cache_with(&dir, key.clone(), Some(prefix)),
                ),
                &restore_id,
            ),
        ];
        let save = with_condition(
            uses(
                &format!("Save the {name} cache"),
                CACHE_SAVE,
                cache_with(&dir, key, None),
            ),
            &format!(
                "{} && steps.{restore_id}.outputs.cache-hit != 'true'",
                self.save_branch.github_condition()
            ),
        );
        GithubCache { restore, save }
    }

    /// The command that prints the package manager's cache folder, the one setup-node caches.
    fn cache_dir_command(&self) -> &'static str {
        match self.manager.manager {
            Manager::Npm => "npm config get cache",
            Manager::Pnpm => "pnpm store path --silent",
            Manager::Yarn if self.manager.is_yarn_classic() => "yarn cache dir",
            Manager::Yarn => "yarn config get cacheFolder",
        }
    }
}
