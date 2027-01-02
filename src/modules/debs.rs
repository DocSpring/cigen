//! A cache of the `.deb` files apt downloads, shared by the modules that install system packages
//! (`playwright`'s browser dependencies, `apt`'s own list).
//!
//! While it installs, apt is told to keep what it downloads in a folder of the module's own,
//! which the cache restores, so a run whose packages are cached doesn't wait on a slow mirror.
//! Afterwards a prune step removes that setting and deletes every `.deb` that isn't an installed
//! package at its installed version, and the cache is saved under a key named for the files
//! left, so it follows the mirror. Each module has its own folder, apt setting and keys, so a job
//! can list two and neither's prune touches the other's files.
//!
//! On GitHub only `save_branch` saves, under a trigger that runs its own ref's code
//! (`modules::save_branch`). On CircleCI every branch saves under a key naming it, and restores
//! its own newest cache first, then `save_branch`'s.
use crate::modules::steps::{
    CACHE_RESTORE, CACHE_SAVE, cache_with, restore_cache, run, run_with_env, save_cache, uses,
    with_condition, with_id,
};
use crate::schema::Step;
use std::collections::BTreeMap;

/// Root has no `sudo` in many container images, and needs none.
pub const SUDO: &str = "SUDO=$([ \"$(id -u)\" = 0 ] || echo sudo)\n";

/// Opens a shell `if` that's true off Linux (a `macos:` job), where apt has nothing to install.
pub const NOT_LINUX: &str = "if [ \"$(uname -s)\" != Linux ]; then\n";

/// One module's `.deb` cache.
pub struct Debs {
    /// The folder under `~/.cache` that holds the `.deb` files.
    pub dir: &'static str,
    /// The file in `/etc/apt/apt.conf.d` that points apt at the folder while it installs.
    pub conf: &'static str,
    /// What the steps' names call the packages (`Playwright's system packages`).
    pub label: &'static str,
}

impl Debs {
    /// The folder, as a cache path.
    pub fn path(&self) -> String {
        format!("~/.cache/{}", self.dir)
    }

    /// Points apt's archive directory at the folder, keeping what it downloads. Runs after
    /// [`SUDO`] is set; the install command follows it.
    pub fn keep_downloads(&self) -> String {
        format!(
            "debs=\"$HOME/.cache/{dir}\"\n\
             mkdir -p \"$debs/partial\"\n\
             echo \"Dir::Cache::Archives \\\"$debs/\\\"; APT::Keep-Downloaded-Packages \\\"true\\\";\" | $SUDO tee /etc/apt/apt.conf.d/{conf} >/dev/null\n",
            dir = self.dir,
            conf = self.conf,
        )
    }

    /// Removes the apt setting (always, so a self-hosted runner isn't left with it), then keeps
    /// only the `.deb` files of packages installed at exactly that version, and counts them in
    /// `$count`. Runs after [`SUDO`] is set.
    ///
    /// `env $SUDO …`, not `$SUDO …`: a command word that expands could be `cd` as far as cigen's
    /// working-directory check can tell, which would make every job using the module always run.
    /// `env` runs a program, never a builtin, so the check passes. Leave the `env` in.
    /// `${SUDO:+…}` adds nothing when it's empty and one word when it isn't, quoted (ShellCheck's
    /// SC2086, #584).
    pub fn prune_script(&self) -> String {
        format!(
            r#"env ${{SUDO:+"$SUDO"}} rm -f /etc/apt/apt.conf.d/{conf}
debs="$HOME/.cache/{dir}"
mkdir -p "$debs"
env ${{SUDO:+"$SUDO"}} chown -R "$(id -u):$(id -g)" "$debs"
rm -rf "$debs/partial" "$debs/lock"
count=0
for deb in "$debs"/*.deb; do
  [ -e "$deb" ] || continue
  package=$(dpkg-deb -f "$deb" Package)
  version=$(dpkg-deb -f "$deb" Version)
  # `grep` without `-q` reads all its input, so the pipe's status is grep's (SC2337).
  if dpkg-query -W -f='${{Version}}\n' "$package" 2>/dev/null | grep -xF "$version" >/dev/null; then
    count=$((count + 1))
  else
    rm -f "$deb"
  fi
done
"#,
            conf = self.conf,
            dir = self.dir,
        )
    }

    /// The GitHub steps: restore the newest cache under `prefix`, run `install` (which starts
    /// with [`SUDO`] and [`Debs::keep_downloads`]), prune, and save under `prefix` and the names
    /// of the files left when `save` holds, there's a file left and the key is new. `ids` are the
    /// restore's and the prune's step ids. Every step runs on Linux only.
    pub fn github_steps(
        &self,
        (debs, prune): (&str, &str),
        prefix: &str,
        install: String,
        save: &str,
    ) -> Vec<Step> {
        let linux = "runner.os == 'Linux'";
        let label = self.label;
        let path = self.path();
        // The key's prefix reaches the script through `env`, never pasted into it (#584).
        let prune_script = format!(
            "{SUDO}{}names=$(for deb in \"$debs\"/*; do if [ -e \"$deb\" ]; then printf '%s\\n' \"${{deb##*/}}\"; fi; done | sort | cksum | cut -d ' ' -f 1)\n\
             {{\n  echo \"count=$count\"\n  echo \"key=${{CIGEN_DEBS_PREFIX}}$names\"\n}} >> \"$GITHUB_OUTPUT\"\n",
            self.prune_script()
        );
        let prune_env = BTreeMap::from([("CIGEN_DEBS_PREFIX".to_string(), prefix.to_string())]);
        vec![
            // No cache has this key, so the restore takes the newest under the prefix.
            with_condition(
                with_id(
                    uses(
                        &format!("Restore {label}"),
                        CACHE_RESTORE,
                        cache_with(&path, format!("{prefix}newest"), Some(prefix.to_string())),
                    ),
                    debs,
                ),
                linux,
            ),
            with_condition(run(&format!("Install {label}"), install), linux),
            with_condition(
                with_id(
                    run_with_env(&format!("Prune {label}"), prune_env, prune_script),
                    prune,
                ),
                &format!("always() && {linux}"),
            ),
            with_condition(
                uses(
                    &format!("Save {label}"),
                    CACHE_SAVE,
                    cache_with(&path, format!("${{{{ steps.{prune}.outputs.key }}}}"), None),
                ),
                &format!(
                    "{linux} && {save} && steps.{prune}.outputs.count != '0' && steps.{debs}.outputs.cache-matched-key != steps.{prune}.outputs.key"
                ),
            ),
        ]
    }

    /// The CircleCI steps: restore this branch's newest cache under `prefix`, then
    /// `save_branch`'s; run `install` (after [`SUDO`], on Linux only); prune, writing the names
    /// of the files left to `list`, in `dir`; and save under `prefix`, the branch and a checksum
    /// of `list_key` (`list` as the key reads it), which CircleCI skips when the key is there
    /// already. With no `.deb` left (an
    /// image that has the packages already), the folder goes, so the save stores nothing. Off
    /// Linux (a `macos:` job) the install and prune stop at once.
    pub fn circleci_steps(
        &self,
        prefix: &str,
        save_branch: &str,
        install: &str,
        (dir, list, list_key): (&str, &str, &str),
    ) -> Vec<Step> {
        let label = self.label;
        let prune = format!(
            "mkdir -p {dir}\n{NOT_LINUX}  : > \"{list}\"\n  exit 0\nfi\n\
             {SUDO}{}if [ \"$count\" = 0 ]; then rm -rf \"$debs\"; fi\n\
             {{ ls \"$debs\" 2>/dev/null || true; }} | sort > \"{list}\"\n",
            self.prune_script()
        );
        vec![
            restore_cache(
                &format!("Restore {label}"),
                branch_keys(prefix, save_branch),
            ),
            run(
                &format!("Install {label}"),
                format!(
                    "{NOT_LINUX}  echo \"Not on Linux, so there are no system packages to install\"\n  exit 0\nfi\n{SUDO}{install}"
                ),
            ),
            always(run(&format!("Prune {label}"), prune)),
            save_cache(
                &format!("Save {label}"),
                format!("{prefix}{{{{ .Branch }}}}~{{{{ checksum \"{list_key}\" }}}}"),
                vec![self.path()],
            ),
        ]
    }
}

/// `step` with CircleCI's `when: always`, so it runs after a failed step too.
pub fn always(mut step: Step) -> Step {
    if let Step::Run(run) = &mut step {
        run.extra.insert("when".to_string(), "always".into());
    }
    step
}

/// The keys a CircleCI restore tries: this branch's newest cache, then `save_branch`'s.
pub fn branch_keys(prefix: &str, save_branch: &str) -> Vec<String> {
    vec![
        format!("{prefix}{{{{ .Branch }}}}~"),
        format!("{prefix}{save_branch}~"),
    ]
}
