//! The steps the playwright module adds on CircleCI.
//!
//! The same steps as on GitHub Actions, with CircleCI's cache: it has no step outputs, so the
//! version step writes what the keys need to files in the job's checkout (under `path`'s
//! `node_modules/.cache`, so two jobs on one machine never read each other's), and the keys read
//! them with `checksum`. CircleCI's cache is one scope for every branch, so each branch saves under a key
//! that names it (`~` can't be in a branch name, so no branch's key starts with another's), and
//! restores its own cache first, then `save_branch`'s. A branch never restores another feature
//! branch's browsers or packages.
use super::Playwright;
use super::expand::{BROWSERS_DIR, DEBS_DIR, OS_RELEASE, PRUNE_SCRIPT, SUDO, VERSION_ID};
use crate::modules::steps::{restore_cache, run, save_cache};
use crate::modules::{Expansion, in_path};
use crate::schema::Step;

impl Playwright {
    pub(super) fn circleci(&self, save_branch: &str) -> Expansion {
        let browsers = self.browsers.join(" ");
        let files = Files::new(&self.path, &self.id(VERSION_ID));
        // The browsers follow Playwright's version, the OS release and which browsers; the
        // system packages only the OS release and which browsers.
        let write = format!(
            "os=$({OS_RELEASE})\n\
             mkdir -p {dir}\n\
             printf '%s\\n' \"$os\" {set} > \"{os}\"\n\
             printf '%s\\n' \"$version\" \"$os\" {list} > \"{version}\"\n",
            set = self.browser_set().join("+"),
            list = self.browsers.join("-"),
            dir = files.dir,
            os = files.os,
            version = files.version,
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
            branch_keys(&browsers_prefix, save_branch),
        ));
        if self.deb_cache {
            before.extend(self.circleci_deb_steps(&browsers, &files, save_branch));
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

    /// Restore the newest `.deb` cache for this branch (or `save_branch`), install the system
    /// packages through it, prune it to the packages installed, and save it under a key named for
    /// exactly those packages, which CircleCI skips when it's there already.
    fn circleci_deb_steps(&self, browsers: &str, files: &Files, save_branch: &str) -> Vec<Step> {
        let prefix = format!(
            "playwright-debs-v2-{{{{ arch }}}}-{{{{ checksum \"{}\" }}}}-",
            files.os
        );
        // With no `.deb` left (an image that has the packages already), the directory goes, so
        // the save finds nothing to save. Off Linux there are no packages, and an empty list.
        let prune = format!(
            "mkdir -p {dir}\n{NOT_LINUX}  : > \"{list}\"\n  exit 0\nfi\n\
             {SUDO}{PRUNE_SCRIPT}if [ \"$count\" = 0 ]; then rm -rf \"$debs\"; fi\n\
             {{ ls \"$debs\" 2>/dev/null || true; }} | sort > \"{list}\"\n",
            dir = files.dir,
            list = files.debs
        );
        vec![
            restore_cache(
                "Restore Playwright's system packages",
                branch_keys(&prefix, save_branch),
            ),
            run(
                "Install Playwright's system packages",
                format!(
                    "{NOT_LINUX}  echo \"Not on Linux, so there are no system packages to install\"\n  exit 0\nfi\n{SUDO}{}",
                    self.install_deps_script(browsers)
                ),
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

/// Opens a shell `if` that's true off Linux (a `macos:` job), where apt has nothing to install.
const NOT_LINUX: &str = "if [ \"$(uname -s)\" != Linux ]; then\n";

/// The files the keys read, relative to the working directory: in the job's own checkout, under
/// `path`'s `node_modules/.cache`, named for the module's step id so two playwright modules in
/// one job keep their own.
struct Files {
    dir: String,
    os: String,
    version: String,
    debs: String,
}

impl Files {
    fn new(path: &str, id: &str) -> Self {
        let dir = in_path(path, "node_modules/.cache/cigen-playwright");
        Self {
            os: format!("{dir}/{id}-os"),
            version: format!("{dir}/{id}-browsers"),
            debs: format!("{dir}/{id}-debs"),
            dir,
        }
    }
}

/// `step` with CircleCI's `when: always`, so it runs after a failed step too.
fn always(mut step: Step) -> Step {
    if let Step::Run(run) = &mut step {
        run.extra.insert("when".to_string(), "always".into());
    }
    step
}

/// The keys a restore tries: this branch's newest cache, then `save_branch`'s.
fn branch_keys(prefix: &str, save_branch: &str) -> Vec<String> {
    vec![
        format!("{prefix}{{{{ .Branch }}}}~"),
        format!("{prefix}{save_branch}~"),
    ]
}
