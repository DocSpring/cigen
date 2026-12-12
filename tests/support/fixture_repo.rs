//! A throwaway git repository with a `.cigen/` config, for end-to-end tests that generate a
//! workflow and run it in mockci.

use std::path::{Path, PathBuf};
use tempfile::TempDir;

pub struct FixtureRepo {
    dir: TempDir,
}

impl FixtureRepo {
    /// An empty repository on `main`.
    pub fn new() -> Self {
        let repo = Self {
            dir: tempfile::tempdir().expect("create temp dir"),
        };
        repo.git(&["init", "--quiet", "--initial-branch=main"]);
        repo.git(&["config", "user.email", "mockci@example.com"]);
        repo.git(&["config", "user.name", "mockci"]);
        repo.git(&["config", "commit.gpgsign", "false"]);
        repo
    }

    pub fn path(&self) -> &Path {
        self.dir.path()
    }

    pub fn write(&self, path: &str, contents: &str) -> &Self {
        let full: PathBuf = self.path().join(path);
        std::fs::create_dir_all(full.parent().expect("path has a parent")).expect("create dirs");
        std::fs::write(&full, contents).expect("write file");
        self
    }

    /// Runs `cigen generate` in the repository, as a developer would.
    pub fn generate(&self) -> &Self {
        super::cigen()
            .args(["generate", "--config", ".cigen"])
            .current_dir(self.path())
            .assert()
            .success();
        self
    }

    /// Runs `cigen generate`, which may fail only for a step cigen refuses (`strict_inputs`):
    /// then it writes no workflow, and the job can't skip.
    pub fn generate_unless_refused(&self) -> &Self {
        if let Err(error) = self.try_generate() {
            assert!(super::says_refused(&error), "{error}");
        }
        self
    }

    /// Sets `strict_inputs: false` in the config and generates, for a test of the text it writes
    /// for a step cigen refuses. The setting stays: it's in each job's definition digest, so
    /// putting the config back would leave the workflow stale and every job running.
    pub fn generate_set_aside(&self) -> &Self {
        let path = [".cigen/config.yml", "cigen.yml"]
            .into_iter()
            .map(|path| self.path().join(path))
            .find(|path| path.is_file())
            .expect("a config file");
        let text = std::fs::read_to_string(&path).expect("read the config");
        if !text.starts_with("strict_inputs: false\n") {
            std::fs::write(&path, format!("strict_inputs: false\n{text}"))
                .expect("write the config");
        }
        self.try_generate()
            .expect("generate with the step set aside");
        self
    }

    /// Runs `cigen generate` like [`Self::generate`], returning its error output when it fails.
    pub fn try_generate(&self) -> Result<(), String> {
        let output = super::cigen()
            .args(["generate", "--config", ".cigen"])
            .current_dir(self.path())
            .output()
            .expect("run cigen generate");
        if output.status.success() {
            Ok(())
        } else {
            Err(String::from_utf8_lossy(&output.stderr).into_owned())
        }
    }

    /// Commits everything and returns the new commit's sha.
    pub fn commit(&self, message: &str) -> String {
        self.git(&["add", "--all"]);
        self.git(&["commit", "--quiet", "--allow-empty", "-m", message]);
        self.git(&["rev-parse", "HEAD"]).trim().to_string()
    }

    /// Commits everything with author and committer dates set to `unix_time`.
    pub fn commit_at(&self, message: &str, unix_time: i64) -> String {
        self.git(&["add", "--all"]);
        self.git_at(
            &["commit", "--quiet", "--allow-empty", "-m", message],
            unix_time,
        );
        self.rev("HEAD")
    }

    /// Merges `branch` into the current branch with a merge commit dated `unix_time`.
    pub fn merge(&self, branch: &str, unix_time: i64) -> String {
        self.git_at(
            &[
                "merge",
                "--quiet",
                "--no-ff",
                "-m",
                &format!("Merge {branch}"),
                branch,
            ],
            unix_time,
        );
        self.rev("HEAD")
    }

    pub fn rev(&self, rev: &str) -> String {
        self.git(&["rev-parse", rev]).trim().to_string()
    }

    pub fn git_output(&self, args: &[&str]) -> String {
        self.git(args)
    }

    fn git_at(&self, args: &[&str], unix_time: i64) {
        let date = format!("@{unix_time} +0000");
        let output = cigen_mockci::git::command()
            .args(args)
            .env("GIT_AUTHOR_DATE", &date)
            .env("GIT_COMMITTER_DATE", &date)
            .current_dir(self.path())
            .output()
            .expect("run git");
        assert!(
            output.status.success(),
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    pub fn switch(&self, branch: &str, create: bool) {
        if create {
            self.git(&["switch", "--quiet", "--create", branch]);
        } else {
            self.git(&["switch", "--quiet", branch]);
        }
    }

    fn git(&self, args: &[&str]) -> String {
        // Never inherit GIT_DIR or GIT_INDEX_FILE from a git hook running these tests.
        cigen_mockci::git::run(args, self.path()).expect("git")
    }
}
