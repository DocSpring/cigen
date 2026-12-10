//! The steps the playwright module adds on GitHub Actions.
//!
//! The browsers are cached by Playwright's version and the OS release. On Linux, the system
//! packages they need are installed with apt told to keep the `.deb` files it downloads in a
//! directory the cache restores, so a run whose packages are cached doesn't wait on a slow
//! mirror. That cache is saved under a key named for the packages it holds, so it follows the
//! mirror. Only `save_branch` saves either cache, under a trigger that runs its own ref's code
//! (`modules::save_branch`); other branches read them and never write them, so pull requests
//! don't evict them from the repository's 10 GB cache.
use super::Playwright;
use crate::modules::Expansion;
use crate::modules::steps::{
    CACHE_RESTORE, CACHE_SAVE, cache_with, run, run_with_env, step_id, uses, with_condition,
    with_id,
};
use crate::schema::Step;
use std::collections::BTreeMap;

/// Where Playwright keeps its browsers on Linux (and, through a link, on macOS), and where apt
/// keeps the `.deb` files.
pub(super) const BROWSERS_DIR: &str = "~/.cache/ms-playwright";
pub(super) const DEBS_DIR: &str = "~/.cache/playwright-debs";
/// The apt configuration the module writes while it installs, and removes after.
const APT_CONF: &str = "/etc/apt/apt.conf.d/90cigen-playwright-debs";

pub(super) const VERSION_ID: &str = "playwright_version";
const BROWSERS_ID: &str = "playwright_browsers";
const DEBS_ID: &str = "playwright_debs";
const PRUNE_ID: &str = "playwright_debs_prune";

/// A checksum of the runner's OS release: Playwright downloads a build per distribution, and
/// per macOS release (its major and minor version; macOS has no `/etc/os-release`). On Linux it
/// reads the same bytes it always has, so Linux keys don't change.
pub(super) const OS_RELEASE: &str = "{ if [ \"$(uname -s)\" = Darwin ]; then sw_vers -productVersion | cut -d . -f 1,2; else cat /etc/os-release 2>/dev/null; fi; } | cksum | cut -d ' ' -f 1";

/// On macOS Playwright keeps its browsers in `~/Library/Caches/ms-playwright`. Linking that to
/// [`BROWSERS_DIR`] puts them where the cache saves and restores on every OS, and the tests find
/// them through the link with no setting of their own. A directory already there (a runner
/// that has browsers) is left alone.
const MACOS_BROWSERS_LINK: &str = r#"if [ "$(uname -s)" = Darwin ]; then
  library="$HOME/Library/Caches/ms-playwright"
  mkdir -p "$HOME/.cache/ms-playwright" "$HOME/Library/Caches"
  if [ ! -e "$library" ] && [ ! -L "$library" ]; then
    ln -s "$HOME/.cache/ms-playwright" "$library"
  fi
fi
"#;

/// Root has no `sudo` in many container images, and needs none.
pub(super) const SUDO: &str = "SUDO=$([ \"$(id -u)\" = 0 ] || echo sudo)\n";

impl Playwright {
    pub(super) fn github(&self) -> Expansion {
        let browsers = self.browsers.join(" ");
        let version = self.id(VERSION_ID);
        let restored = self.id(BROWSERS_ID);
        // Playwright downloads a build per distribution into the same directory, so the OS
        // release is part of the key.
        let browsers_key = format!(
            "playwright-browsers-v2-${{{{ runner.os }}}}-${{{{ runner.arch }}}}-${{{{ steps.{version}.outputs.os }}}}-${{{{ steps.{version}.outputs.version }}}}-{}",
            self.browsers.join("-")
        );
        let mut before = vec![
            with_id(
                run(
                    "Find Playwright's version",
                    self.version_script(&format!(
                        "echo \"version=$version\" >> \"$GITHUB_OUTPUT\"\n\
                         echo \"os=$({OS_RELEASE})\" >> \"$GITHUB_OUTPUT\"\n"
                    )),
                ),
                &version,
            ),
            with_id(
                uses(
                    "Restore Playwright's browsers",
                    CACHE_RESTORE,
                    cache_with(BROWSERS_DIR, browsers_key.clone(), None),
                ),
                &restored,
            ),
        ];
        if self.deb_cache {
            before.extend(self.deb_steps(&browsers));
        }
        let with_deps = if self.system_deps && !self.deb_cache {
            " --with-deps"
        } else {
            ""
        };
        before.push(run(
            "Install Playwright's browsers",
            self.in_path(&format!(
                "{} playwright install{with_deps} {browsers}",
                self.exec
            )),
        ));
        before.push(with_condition(
            uses(
                "Save Playwright's browsers",
                CACHE_SAVE,
                cache_with(BROWSERS_DIR, browsers_key, None),
            ),
            &format!(
                "{} && steps.{restored}.outputs.cache-hit != 'true'",
                self.save_branch.github_condition()
            ),
        ));
        Expansion {
            before,
            ..Default::default()
        }
    }

    /// A step id, suffixed with `path` so two playwright modules in one job don't share one.
    pub(super) fn id(&self, base: &str) -> String {
        step_id(base, &self.path)
    }

    /// Finds the installed Playwright's `$version`, links macOS's browser directory to the cached
    /// one ([`MACOS_BROWSERS_LINK`]), then runs `write` to keep the version with the OS release
    /// ([`OS_RELEASE`]). Fails when Playwright isn't installed: `exec` never downloads it.
    pub(super) fn version_script(&self, write: &str) -> String {
        let find = self.in_path(&format!("{} playwright --version", self.exec));
        format!(
            "version=$({find} | sed -n 's/^Version //p')\n\
             if [ -z \"$version\" ]; then\n  \
               echo \"Playwright isn't installed in {place}; install the project's dependencies first (the node module does)\" >&2\n  \
               exit 1\n\
             fi\n\
             {MACOS_BROWSERS_LINK}{write}",
            place = if self.path == "." {
                "the project".to_string()
            } else {
                format!("'{}'", self.path)
            },
        )
    }

    /// Restore the newest `.deb` cache for this architecture, OS release and browsers, install the
    /// system packages through it, prune it to the packages installed, and save it from
    /// `save_branch` under a key named for exactly those packages, when that's new.
    fn deb_steps(&self, browsers: &str) -> Vec<Step> {
        let linux = "runner.os == 'Linux'";
        let (version, debs, prune) = (self.id(VERSION_ID), self.id(DEBS_ID), self.id(PRUNE_ID));
        // Jobs with other browsers need other packages, so each browser set has its own
        // caches. Browser names have no `+` or `_`, so one set's prefix never starts another's.
        let set = self.browser_set();
        let prefix = format!(
            "playwright-debs-v2-${{{{ runner.arch }}}}-${{{{ steps.{version}.outputs.os }}}}-{}_",
            set.join("+")
        );
        let install = format!("{SUDO}{}", self.install_deps_script(browsers));
        // The key's prefix reaches the script through `env`, never pasted into it (#584).
        let prune_script = format!(
            "{SUDO}{PRUNE_SCRIPT}names=$(for deb in \"$debs\"/*; do if [ -e \"$deb\" ]; then printf '%s\\n' \"${{deb##*/}}\"; fi; done | sort | cksum | cut -d ' ' -f 1)\n\
             {{\n  echo \"count=$count\"\n  echo \"key=${{CIGEN_DEBS_PREFIX}}$names\"\n}} >> \"$GITHUB_OUTPUT\"\n"
        );
        let prune_env = BTreeMap::from([("CIGEN_DEBS_PREFIX".to_string(), prefix.clone())]);
        vec![
            // No cache has this key, so the restore takes the newest under the prefix.
            with_condition(
                with_id(
                    uses(
                        "Restore Playwright's system packages",
                        CACHE_RESTORE,
                        cache_with(DEBS_DIR, format!("{prefix}newest"), Some(prefix.clone())),
                    ),
                    &debs,
                ),
                linux,
            ),
            with_condition(run("Install Playwright's system packages", install), linux),
            with_condition(
                with_id(
                    run_with_env(
                        "Prune Playwright's system packages",
                        prune_env,
                        prune_script,
                    ),
                    &prune,
                ),
                &format!("always() && {linux}"),
            ),
            with_condition(
                uses(
                    "Save Playwright's system packages",
                    CACHE_SAVE,
                    cache_with(
                        DEBS_DIR,
                        format!("${{{{ steps.{prune}.outputs.key }}}}"),
                        None,
                    ),
                ),
                &format!(
                    "{linux} && {} && steps.{prune}.outputs.count != '0' && steps.{debs}.outputs.cache-matched-key != steps.{prune}.outputs.key",
                    self.save_branch.github_condition()
                ),
            ),
        ]
    }

    /// Points apt's archive directory at the `.deb` cache, keeping what it downloads, and installs
    /// the browsers' system packages. Runs after `SUDO` is set.
    pub(super) fn install_deps_script(&self, browsers: &str) -> String {
        format!(
            "debs=\"$HOME/.cache/playwright-debs\"\n\
             mkdir -p \"$debs/partial\"\n\
             echo \"Dir::Cache::Archives \\\"$debs/\\\"; APT::Keep-Downloaded-Packages \\\"true\\\";\" | $SUDO tee {APT_CONF} >/dev/null\n\
             {}\n",
            self.in_path(&format!("{} playwright install-deps {browsers}", self.exec))
        )
    }

    pub(super) fn in_path(&self, command: &str) -> String {
        if self.path == "." {
            command.to_string()
        } else {
            format!("cd {} && {command}", self.path)
        }
    }
}

/// Removes the apt configuration (always, so a self-hosted runner isn't left with it), then
/// keeps only the `.deb` files of packages installed at exactly that version, and counts them in
/// `$count`. Runs after `SUDO` is set.
///
/// `env $SUDO …`, not `$SUDO …`: a command word that expands could be `cd` as far as cigen's
/// working-directory check can tell, which would make every job using the module always run.
/// `env` runs a program, never a builtin, so the check passes. Leave the `env` in. `${SUDO:+…}`
/// adds nothing when it's empty and one word when it isn't, quoted (ShellCheck's SC2086, #584).
pub(super) const PRUNE_SCRIPT: &str = r#"env ${SUDO:+"$SUDO"} rm -f /etc/apt/apt.conf.d/90cigen-playwright-debs
debs="$HOME/.cache/playwright-debs"
mkdir -p "$debs"
env ${SUDO:+"$SUDO"} chown -R "$(id -u):$(id -g)" "$debs"
rm -rf "$debs/partial" "$debs/lock"
count=0
for deb in "$debs"/*.deb; do
  [ -e "$deb" ] || continue
  package=$(dpkg-deb -f "$deb" Package)
  version=$(dpkg-deb -f "$deb" Version)
  # `grep` without `-q` reads all its input, so the pipe's status is grep's (SC2337).
  if dpkg-query -W -f='${Version}\n' "$package" 2>/dev/null | grep -xF "$version" >/dev/null; then
    count=$((count + 1))
  else
    rm -f "$deb"
  fi
done
"#;
