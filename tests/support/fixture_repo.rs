//! A throwaway git repository with a `.cigen/` config, for end-to-end tests that generate a
//! workflow and run it in mockci.

use std::path::{Path, PathBuf};
use std::process::Command;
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
        let output = Command::new("git")
            .args(args)
            .current_dir(self.path())
            .output()
            .expect("run git");
        assert!(
            output.status.success(),
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).expect("git output is UTF-8")
    }
}
