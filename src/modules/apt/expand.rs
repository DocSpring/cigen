//! The steps the apt module adds. Every step runs on Linux only: on GitHub through `if:`, on
//! CircleCI through a shell test, so a macOS or Windows matrix entry installs nothing.
//!
//! The `.deb` cache is keyed by the architecture, the OS release and the package list, so jobs
//! with other lists keep their own caches (`modules::debs`).
use super::Apt;
use crate::modules::Expansion;
use crate::modules::debs::{Debs, NOT_LINUX, SUDO};
use crate::modules::steps::{run, with_condition, with_id};
use sha2::{Digest, Sha256};

/// The module's `.deb` cache, beside any other module's.
const DEBS: Debs = Debs {
    dir: "cigen-apt-debs",
    conf: "90cigen-apt-debs",
    label: "system packages",
};

const OS_ID: &str = "apt_os";
const DEBS_ID: &str = "apt_debs";
const PRUNE_ID: &str = "apt_debs_prune";
const LINUX: &str = "runner.os == 'Linux'";

/// A checksum of the runner's OS release: another release has other packages.
const OS_RELEASE: &str = "cat /etc/os-release 2>/dev/null | cksum | cut -d ' ' -f 1";

/// Out of the checkout, as the ruby module's key files are (#378). The key's `checksum` reads
/// the absolute path; only mockci sets `MOCKCI_TMP`, to the job's own `/tmp`.
const STATE: &str = "/cigen/apt";

impl Apt {
    pub(super) fn github(&self) -> Expansion {
        let install = self.install_script();
        let before = if self.deb_cache {
            let prefix = format!(
                "apt-debs-v1-${{{{ runner.arch }}}}-${{{{ steps.{OS_ID}.outputs.os }}}}-{}_",
                self.list_digest()
            );
            let mut steps = vec![with_condition(
                with_id(
                    run(
                        "Find the OS release",
                        format!("echo \"os=$({OS_RELEASE})\" >> \"$GITHUB_OUTPUT\"\n"),
                    ),
                    OS_ID,
                ),
                LINUX,
            )];
            steps.extend(DEBS.github_steps(
                (DEBS_ID, PRUNE_ID),
                &prefix,
                format!("{SUDO}{}{install}", DEBS.keep_downloads()),
                &self.save_branch.github_condition(),
            ));
            steps
        } else {
            vec![with_condition(
                run("Install system packages", format!("{SUDO}{install}")),
                LINUX,
            )]
        };
        Expansion {
            before,
            ..Default::default()
        }
    }

    pub(super) fn circleci(&self, save_branch: &str) -> Expansion {
        let install = self.install_script();
        let before = if self.deb_cache {
            let dir = format!("${{MOCKCI_TMP:-/tmp}}{STATE}");
            let os_key = format!("/tmp{STATE}/os");
            let prefix = format!(
                "apt-debs-v1-{{{{ arch }}}}-{{{{ checksum \"{os_key}\" }}}}-{}-",
                self.list_digest()
            );
            let mut steps = vec![run(
                "Find the OS release",
                format!("mkdir -p {dir}\n{OS_RELEASE} > \"{dir}/os\"\n"),
            )];
            steps.extend(DEBS.circleci_steps(
                &prefix,
                save_branch,
                &format!("{}{install}", DEBS.keep_downloads()),
                (&dir, &format!("{dir}/debs"), &format!("/tmp{STATE}/debs")),
            ));
            steps
        } else {
            vec![run(
                "Install system packages",
                format!(
                    "{NOT_LINUX}  echo \"Not on Linux, so there are no system packages to install\"\n  exit 0\nfi\n{SUDO}{install}"
                ),
            )]
        };
        Expansion {
            before,
            ..Default::default()
        }
    }

    /// `apt-get update`, then the install. Runs after [`SUDO`] is set. `env $SUDO …`, as the
    /// prune script explains (`modules::debs`), and `env` again to set the frontend through
    /// `sudo`, which may refuse a variable on its own command line.
    fn install_script(&self) -> String {
        let packages: Vec<String> = self.packages.iter().map(ToString::to_string).collect();
        format!(
            "env ${{SUDO:+\"$SUDO\"}} apt-get update\n\
             env ${{SUDO:+\"$SUDO\"}} env DEBIAN_FRONTEND=noninteractive apt-get install -y {}\n",
            packages.join(" ")
        )
    }

    /// The first 12 hex digits of a SHA-256 of the sorted package list, for the cache keys: jobs
    /// with other packages keep their own caches.
    fn list_digest(&self) -> String {
        let mut hasher = Sha256::new();
        for package in &self.packages {
            hasher.update(package.to_string().as_bytes());
            hasher.update(b"\n");
        }
        let digest = format!("{:x}", hasher.finalize());
        digest[..12].to_string()
    }
}
