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

    /// `cigen hash` for `job`, as the generated workflow runs it.
    pub fn hash(&self, job: &str) -> String {
        let output = super::cigen()
            .current_dir(self.path())
            .args(["hash", "--job", job, "--config", ".cigen"])
            .output()
            .expect("run cigen hash");
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).expect("utf-8 hash")
    }

    /// Whether `job`'s hash changes when a line is added to `path`.
    pub fn hash_changes_after_changing(&self, job: &str, path: &str) -> bool {
        let before = self.hash(job);
        let contents = std::fs::read_to_string(self.path().join(path)).unwrap_or_default();
        self.write(path, &format!("{contents}# changed\n"));
        before != self.hash(job)
    }

    /// Commits everything and returns the new commit's sha.
    pub fn commit(&self, message: &str) -> String {
        self.git(&["add", "--all"]);
        self.git(&["commit", "--quiet", "--allow-empty", "-m", message]);
        self.git(&["rev-parse", "HEAD"]).trim().to_string()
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
