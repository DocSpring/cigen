//! The steps the playwright module adds on CircleCI.
//!
//! The same steps as on GitHub Actions, with CircleCI's cache: it has no step outputs, so the
//! version step writes what the keys need to files under `/tmp`, and the keys read them with
//! `checksum`. CircleCI's cache is one scope for every branch, so each branch saves under a key
//! that names it (`~` can't be in a branch name, so no branch's key starts with another's), and
//! restores its own cache first, then `save_branch`'s. A branch never restores another feature
//! branch's browsers or packages.
use super::Playwright;
use super::expand::{BROWSERS_DIR, DEBS_DIR, OS_RELEASE, PRUNE_SCRIPT, SUDO, VERSION_ID};
use crate::modules::Expansion;
use crate::modules::steps::{restore_cache, run, save_cache};
use crate::schema::Step;

impl Playwright {
    pub(super) fn circleci(&self) -> Expansion {
        let browsers = self.browsers.join(" ");
        let files = Files::new(&self.id(VERSION_ID));
        // The browsers follow Playwright's version, the OS release and which browsers; the
        // system packages only the OS release and which browsers.
        let write = format!(
            "os=$({OS_RELEASE})\n\
             printf '%s\\n' \"$os\" {set} > \"{os}\"\n\
             printf '%s\\n' \"$version\" \"$os\" {list} > \"{version}\"\n",
            set = self.browser_set().join("+"),
            list = self.browsers.join("-"),
            os = in_tmpdir(&files.os),
            version = in_tmpdir(&files.version),
        );
        let mut before = vec![run(
            "Find Playwright's version",
            format!("{}{write}", self.version_script("")),
        )];
        let browsers_prefix = format!(
            "playwright-browsers-v2-{{{{ arch }}}}-{{{{ checksum \"{}\" }}}}-",
            files.version
        );
        before.push(restore_cache(
            "Restore Playwright's browsers",
            self.branch_keys(&browsers_prefix),
        ));
        if self.deb_cache {
            before.extend(self.circleci_deb_steps(&browsers, &files));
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
        before.push(save_cache(
            "Save Playwright's browsers",
            format!("{browsers_prefix}{{{{ .Branch }}}}~"),
            vec![BROWSERS_DIR.to_string()],
        ));
        Expansion {
            before,
            ..Default::default()
        }
    }

    /// The keys a restore tries: this branch's newest cache, then `save_branch`'s.
    fn branch_keys(&self, prefix: &str) -> Vec<String> {
        let mut keys = vec![format!("{prefix}{{{{ .Branch }}}}~")];
        keys.push(format!("{prefix}{}~", self.save_branch));
        keys
    }

    /// Restore the newest `.deb` cache for this branch (or `save_branch`), install the system
    /// packages through it, prune it to the packages installed, and save it under a key named for
    /// exactly those packages, which CircleCI skips when it's there already.
    fn circleci_deb_steps(&self, browsers: &str, files: &Files) -> Vec<Step> {
        let prefix = format!(
            "playwright-debs-v2-{{{{ arch }}}}-{{{{ checksum \"{}\" }}}}-",
            files.os
        );
        let prune = format!(
            "{SUDO}{PRUNE_SCRIPT}if [ \"$count\" = 0 ]; then rm -rf \"$debs\"; fi\n\
             ls \"$debs\" 2>/dev/null | sort > \"{}\"\n",
            in_tmpdir(&files.debs)
        );
        vec![
            restore_cache(
                "Restore Playwright's system packages",
                self.branch_keys(&prefix),
            ),
            run(
                "Install Playwright's system packages",
                format!("{SUDO}{}", self.install_deps_script(browsers)),
            ),
            always(run("Prune Playwright's system packages", prune)),
            save_cache(
                "Save Playwright's system packages",
                format!(
                    "{prefix}{{{{ .Branch }}}}~{{{{ checksum \"{}\" }}}}",
                    files.debs
                ),
                vec![DEBS_DIR.to_string()],
            ),
        ]
    }

    /// The browsers, sorted and without repeats: jobs with other browsers need other packages.
    pub(super) fn browser_set(&self) -> Vec<&str> {
        let mut set: Vec<&str> = self.browsers.iter().map(String::as_str).collect();
        set.sort_unstable();
        set.dedup();
        set
    }
}

/// The files the keys read, under `/tmp`, named for the module's step id so two playwright
/// modules in one job keep their own.
struct Files {
    os: String,
    version: String,
    debs: String,
}

impl Files {
    fn new(id: &str) -> Self {
        Self {
            os: format!("/tmp/cigen-{id}-os"),
            version: format!("/tmp/cigen-{id}-browsers"),
            debs: format!("/tmp/cigen-{id}-debs"),
        }
    }
}

/// `path` under `/tmp`, as a step writes it: through `$TMPDIR` when that's set (mockci gives each
/// job its own), which is where `checksum` reads it.
fn in_tmpdir(path: &str) -> String {
    match path.strip_prefix("/tmp/") {
        Some(rest) => format!("${{TMPDIR:-/tmp}}/{rest}"),
        None => path.to_string(),
    }
}

/// `step` with CircleCI's `when: always`, so it runs after a failed step too.
fn always(mut step: Step) -> Step {
    if let Step::Run(run) = &mut step {
        run.extra.insert("when".to_string(), "always".into());
    }
    step
}
