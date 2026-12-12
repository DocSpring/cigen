//! The steps the java module adds on CircleCI. The job's image provides the JDK (its tag is hashed
//! as a pin), so the module adds only the caches, with the same contents and the same files in
//! their keys as on GitHub.
//!
//! `{{ checksum }}` reads one file, so a first step writes a checksum of every file the key covers
//! to `/tmp/cigen/java/<path>/maven-key`, as the ruby module writes its `ruby-key`. Every branch
//! shares CircleCI's cache, so each branch saves under a key with its own name and restores only
//! its own saves or `save_branch`'s, as the ruby module does: a branch can't put artifacts in
//! front of `save_branch`.
use super::Java;
use super::expand::{DISTS, REPOSITORY};
use crate::modules::Expansion;
use crate::modules::in_path;
use crate::modules::steps::{restore_cache, run, save_cache};
use anyhow::{Result, bail};

/// Where under `/tmp` the key's checksum goes, under the module's `path`.
const JAVA_STATE: &str = "/cigen/java";

impl Java {
    pub(super) fn circleci(&self) -> Result<Expansion> {
        if !self.cache {
            return Ok(Expansion::default());
        }
        let Some(save_branch) = self.save_branch.circleci_branch() else {
            bail!(
                "`save_branch: \"*\"` is for GitHub Actions: on CircleCI every branch already saves under a key of its own, and `save_branch` names the branch the others restore from; set it to a branch, such as `main`"
            );
        };
        let under = match self.path.as_str() {
            "." => String::new(),
            path => format!("/{path}"),
        };
        // Written to `/tmp`, never `$TMPDIR`, since the key reads an absolute path; only mockci
        // sets `MOCKCI_TMP`, to the job's own `/tmp`.
        let dir = format!("${{MOCKCI_TMP:-/tmp}}{JAVA_STATE}{under}");
        let key_file = format!("/tmp{JAVA_STATE}{under}/maven-key");
        let find = "find . \\( -name pom.xml -o -path '*/.mvn/wrapper/maven-wrapper.properties' -o -path '*/.mvn/extensions.xml' \\) -type f -exec cksum {} + | LC_ALL=C sort -k 3";
        let mut listed = self.in_dir(find);
        let above = self.key_files_above();
        if !above.is_empty() {
            // The files above `path`, from the checkout's root, where the step runs.
            listed = format!(
                "{{ {listed}; for file in {}; do if [ -f \"$file\" ]; then cksum \"$file\"; fi; done; }}",
                above.join(" ")
            );
        }
        let configure = format!("mkdir -p \"{dir}\"\n{listed} > \"{dir}/maven-key\"\n");
        let sum = format!("{{{{ checksum \"{key_file}\" }}}}");
        let prefix = "java-maven-v1-{{ arch }}-";
        let mut before = vec![
            run("Configure the Maven cache", configure),
            restore_cache(
                "Restore Maven's repository",
                vec![
                    format!("{prefix}{{{{ .Branch }}}}~{sum}"),
                    format!("{prefix}{save_branch}~{sum}"),
                    format!("{prefix}{save_branch}~"),
                ],
            ),
            run(
                "Remove the project's artifacts and SNAPSHOTs from Maven's repository",
                self.clean(),
            ),
        ];
        let mut after = vec![
            run(
                "Remove the project's artifacts and SNAPSHOTs before saving",
                self.clean(),
            ),
            save_cache(
                "Save Maven's repository",
                format!("{prefix}{{{{ .Branch }}}}~{sum}"),
                vec![REPOSITORY.to_string()],
            ),
        ];
        if self.wrapper {
            let wrapper = format!(
                "java-maven-wrapper-v1-{{{{ arch }}}}-{{{{ checksum \"{}\" }}}}-",
                in_path(&self.path, super::WRAPPER)
            );
            before.push(restore_cache(
                "Restore the Maven wrapper",
                vec![
                    format!("{wrapper}{{{{ .Branch }}}}~"),
                    format!("{wrapper}{save_branch}~"),
                ],
            ));
            after.push(save_cache(
                "Save the Maven wrapper",
                format!("{wrapper}{{{{ .Branch }}}}~"),
                vec![DISTS.to_string()],
            ));
        }
        Ok(Expansion {
            before,
            after,
            ..Default::default()
        })
    }

    fn in_dir(&self, command: &str) -> String {
        if self.path == "." {
            command.to_string()
        } else {
            format!("(cd {} && {command})", self.path)
        }
    }
}
