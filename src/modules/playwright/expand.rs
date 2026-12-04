//! The steps the playwright module adds on GitHub Actions.
//!
//! The browsers are cached by Playwright's version. On Linux, the system packages they need are
//! installed with apt told to keep the `.deb` files it downloads in a directory the cache
//! restores, so a run whose packages are cached doesn't wait on a slow mirror. Only
//! `save_branch` saves that cache: other branches read it and never write it.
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

impl Playwright {
    pub(super) fn github(&self) -> Expansion {
        let browsers = self.browsers.join(" ");
        let mut before = vec![
            with_id(
                run("Find Playwright's version", self.version_script()),
                VERSION_ID,
            ),
            uses(
                "Cache Playwright's browsers",
                CACHE,
                cache_with(
                    BROWSERS_DIR,
                    format!(
                        "playwright-browsers-v1-${{{{ runner.os }}}}-${{{{ runner.arch }}}}-${{{{ steps.{VERSION_ID}.outputs.version }}}}-{}",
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
            after: Vec::new(),
        }
    }

    /// Writes the installed Playwright's version, and a checksum of the runner's OS release,
    /// to the step's outputs. Fails when Playwright isn't installed, rather than letting `npx`
    /// download whatever version is latest.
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
                format!("`{}`", self.path)
            },
        )
    }

    /// Restore the `.deb` cache, install the system packages through it, prune it to the
    /// packages installed, and save it from `save_branch` when it changed.
    fn deb_steps(&self, browsers: &str) -> Vec<Step> {
        let linux = "runner.os == 'Linux'";
        let prefix = format!(
            "playwright-debs-v1-${{{{ runner.arch }}}}-${{{{ steps.{VERSION_ID}.outputs.os }}}}-"
        );
        let key = format!(
            "{prefix}${{{{ steps.{VERSION_ID}.outputs.version }}}}-{}",
            self.browsers.join("-")
        );
        let install = format!(
            "debs=\"$HOME/.cache/playwright-debs\"\n\
             mkdir -p \"$debs/partial\"\n\
             echo \"Dir::Cache::Archives \\\"$debs/\\\"; APT::Keep-Downloaded-Packages \\\"true\\\";\" | sudo tee {APT_CONF} >/dev/null\n\
             {}\n",
            self.in_path(&format!("{} playwright install-deps {browsers}", self.exec))
        );
        vec![
            with_condition(
                with_id(
                    uses(
                        "Restore Playwright's system packages",
                        CACHE_RESTORE,
                        cache_with(DEBS_DIR, key.clone(), Some(prefix)),
                    ),
                    DEBS_ID,
                ),
                linux,
            ),
            with_condition(run("Install Playwright's system packages", install), linux),
            with_condition(
                with_id(
                    run("Prune Playwright's system packages", PRUNE_SCRIPT),
                    PRUNE_ID,
                ),
                &format!("always() && {linux}"),
            ),
            with_condition(
                uses(
                    "Save Playwright's system packages",
                    CACHE_SAVE,
                    cache_with(DEBS_DIR, key, None),
                ),
                &format!(
                    "{linux} && github.ref == 'refs/heads/{}' && steps.{DEBS_ID}.outputs.cache-hit != 'true' && steps.{PRUNE_ID}.outputs.count != '0'",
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
const PRUNE_SCRIPT: &str = r#"sudo rm -f /etc/apt/apt.conf.d/90cigen-playwright-debs
debs="$HOME/.cache/playwright-debs"
mkdir -p "$debs"
sudo chown -R "$(id -u):$(id -g)" "$debs"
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
