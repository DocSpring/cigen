//! The steps the playwright module adds on GitHub Actions.
//!
//! The browsers are cached by Playwright's version and the OS release. On Linux, the system
//! packages they need are installed with apt told to keep the `.deb` files it downloads in a
//! directory the cache restores, so a run whose packages are cached doesn't wait on a slow
//! mirror. Only `save_branch` saves that cache, under a key named for the packages it holds, so
//! it follows the mirror; other branches read it and never write it.
use super::Playwright;
use crate::modules::Expansion;
use crate::modules::steps::{run, uses};
use crate::schema::Step;
use serde_yaml::Value;
use std::collections::BTreeMap;

/// `actions/cache` v6.1.0, and its `restore` and `save` halves.
const CACHE: &str = "actions/cache@55cc8345863c7cc4c66a329aec7e433d2d1c52a9";
const CACHE_RESTORE: &str = "actions/cache/restore@55cc8345863c7cc4c66a329aec7e433d2d1c52a9";
const CACHE_SAVE: &str = "actions/cache/save@55cc8345863c7cc4c66a329aec7e433d2d1c52a9";

/// Where Playwright keeps its browsers on Linux, and where apt keeps the `.deb` files.
const BROWSERS_DIR: &str = "~/.cache/ms-playwright";
const DEBS_DIR: &str = "~/.cache/playwright-debs";
/// The apt configuration the module writes while it installs, and removes after.
const APT_CONF: &str = "/etc/apt/apt.conf.d/90cigen-playwright-debs";

const VERSION_ID: &str = "playwright_version";
const DEBS_ID: &str = "playwright_debs";
const PRUNE_ID: &str = "playwright_debs_prune";

/// Root has no `sudo` in many container images, and needs none.
const SUDO: &str = "SUDO=$([ \"$(id -u)\" = 0 ] || echo sudo)\n";

impl Playwright {
    pub(super) fn github(&self) -> Expansion {
        let browsers = self.browsers.join(" ");
        let version = self.id(VERSION_ID);
        let mut before = vec![
            with_id(
                run("Find Playwright's version", self.version_script()),
                &version,
            ),
            // Playwright downloads a build per distribution into the same directory, so the
            // OS release is part of the key.
            uses(
                "Cache Playwright's browsers",
                CACHE,
                cache_with(
                    BROWSERS_DIR,
                    format!(
                        "playwright-browsers-v2-${{{{ runner.os }}}}-${{{{ runner.arch }}}}-${{{{ steps.{version}.outputs.os }}}}-${{{{ steps.{version}.outputs.version }}}}-{}",
                        self.browsers.join("-")
                    ),
                    None,
                ),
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
        Expansion {
            before,
            ..Default::default()
        }
    }

    /// A step id, suffixed with `path` so two playwright modules in one job don't share one.
    fn id(&self, base: &str) -> String {
        if self.path == "." {
            return base.to_string();
        }
        // Each character outside `[A-Za-z0-9-]` gets its own escape, so two paths never map to
        // the same id.
        let mut id = format!("{base}_");
        for c in self.path.chars() {
            match c {
                '_' => id.push_str("__"),
                '/' => id.push_str("_s"),
                '.' => id.push_str("_d"),
                '+' => id.push_str("_p"),
                c => id.push(c),
            }
        }
        id
    }

    /// Writes the installed Playwright's version, and a checksum of the runner's OS release,
    /// to the step's outputs. Fails when Playwright isn't installed: `exec` never downloads it.
    fn version_script(&self) -> String {
        let find = self.in_path(&format!("{} playwright --version", self.exec));
        format!(
            "version=$({find} | sed -n 's/^Version //p')\n\
             if [ -z \"$version\" ]; then\n  \
               echo \"Playwright isn't installed in {place}; install the project's dependencies first (the node module does)\" >&2\n  \
               exit 1\n\
             fi\n\
             echo \"version=$version\" >> \"$GITHUB_OUTPUT\"\n\
             echo \"os=$(cat /etc/os-release 2>/dev/null | cksum | cut -d ' ' -f 1)\" >> \"$GITHUB_OUTPUT\"\n",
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
        let mut set: Vec<&str> = self.browsers.iter().map(String::as_str).collect();
        set.sort_unstable();
        set.dedup();
        let prefix = format!(
            "playwright-debs-v2-${{{{ runner.arch }}}}-${{{{ steps.{version}.outputs.os }}}}-{}_",
            set.join("+")
        );
        let install = format!(
            "{SUDO}debs=\"$HOME/.cache/playwright-debs\"\n\
             mkdir -p \"$debs/partial\"\n\
             echo \"Dir::Cache::Archives \\\"$debs/\\\"; APT::Keep-Downloaded-Packages \\\"true\\\";\" | $SUDO tee {APT_CONF} >/dev/null\n\
             {}\n",
            self.in_path(&format!("{} playwright install-deps {browsers}", self.exec))
        );
        let prune_script = format!(
            "{SUDO}{PRUNE_SCRIPT}names=$(ls \"$debs\" | sort | cksum | cut -d ' ' -f 1)\n\
             echo \"key={prefix}$names\" >> \"$GITHUB_OUTPUT\"\n"
        );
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
                    run("Prune Playwright's system packages", prune_script),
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
                    "{linux} && github.ref == 'refs/heads/{}' && steps.{prune}.outputs.count != '0' && steps.{debs}.outputs.cache-matched-key != steps.{prune}.outputs.key",
                    self.save_branch
                ),
            ),
        ]
    }

    fn in_path(&self, command: &str) -> String {
        if self.path == "." {
            command.to_string()
        } else {
            format!("cd {} && {command}", self.path)
        }
    }
}

/// Removes the apt configuration (always, so a self-hosted runner isn't left with it), then
/// keeps only the `.deb` files of packages installed at exactly that version, and counts them.
/// Runs after `SUDO` is set.
const PRUNE_SCRIPT: &str = r#"$SUDO rm -f /etc/apt/apt.conf.d/90cigen-playwright-debs
debs="$HOME/.cache/playwright-debs"
mkdir -p "$debs"
$SUDO chown -R "$(id -u):$(id -g)" "$debs"
rm -rf "$debs/partial" "$debs/lock"
count=0
for deb in "$debs"/*.deb; do
  [ -e "$deb" ] || continue
  package=$(dpkg-deb -f "$deb" Package)
  version=$(dpkg-deb -f "$deb" Version)
  if dpkg-query -W -f='${Version}\n' "$package" 2>/dev/null | grep -qxF "$version"; then
    count=$((count + 1))
  else
    rm -f "$deb"
  fi
done
echo "count=$count" >> "$GITHUB_OUTPUT"
"#;

fn cache_with(path: &str, key: String, restore_prefix: Option<String>) -> BTreeMap<String, Value> {
    let mut with = BTreeMap::new();
    with.insert("path".to_string(), Value::from(path));
    with.insert("key".to_string(), Value::from(key));
    if let Some(prefix) = restore_prefix {
        with.insert("restore-keys".to_string(), Value::from(prefix));
    }
    with
}

fn with_id(mut step: Step, id: &str) -> Step {
    let extra = match &mut step {
        Step::Run(run) => &mut run.extra,
        Step::Uses(uses) => &mut uses.extra,
        _ => unreachable!("the module only builds run and uses steps"),
    };
    extra.insert("id".to_string(), id.into());
    step
}

fn with_condition(mut step: Step, condition: &str) -> Step {
    match &mut step {
        Step::Run(run) => run.condition = Some(condition.to_string()),
        Step::Uses(uses) => uses.condition = Some(condition.to_string()),
        _ => unreachable!("the module only builds run and uses steps"),
    }
    step
}
