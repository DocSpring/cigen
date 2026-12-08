//! A partial clone (`--filter=blob:none`) with a sparse checkout, as fast defaults' planner
//! checks out: the files outside the sparse set are skip-worktree, and their blobs aren't in the
//! clone until something fetches them.
#![allow(dead_code)]

use super::fixture_repo::FixtureRepo;
use std::path::{Path, PathBuf};

/// Runs git in `dir` with git's own lazy fetching allowed (the test's checkouts need it; cigen's
/// own git never fetches lazily). Through `cigen::git::command`, so a commit hook's `GIT_DIR`
/// doesn't leak in.
pub fn git(dir: &Path, args: &[&str]) -> String {
    let output = cigen::git::command(dir)
        .env_remove(cigen::git::NO_LAZY_FETCH)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

/// The origin, set up to serve a partial clone over `file://`.
pub fn serve(origin: &FixtureRepo) {
    git(origin.path(), &["config", "uploadpack.allowFilter", "true"]);
    git(
        origin.path(),
        &["config", "uploadpack.allowAnySHA1InWant", "true"],
    );
}

pub struct PartialClone {
    pub dir: tempfile::TempDir,
}

impl PartialClone {
    /// A blobless clone of `origin` with only `keep` (non-cone patterns, such as `/.cigen/`)
    /// checked out. With `blobless: false`, a full clone with the same sparse checkout.
    pub fn new(origin: &FixtureRepo, keep: &[&str], blobless: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("file://{}", origin.path().display());
        let mut args = vec!["clone", "--quiet", "--no-checkout"];
        if blobless {
            args.push("--filter=blob:none");
        }
        args.extend([url.as_str(), "clone"]);
        git(dir.path(), &args);
        let clone = Self { dir };
        let mut set = vec!["sparse-checkout", "set", "--no-cone"];
        set.extend_from_slice(keep);
        git(&clone.path(), &set);
        git(&clone.path(), &["checkout", "--quiet"]);
        clone
    }

    pub fn path(&self) -> PathBuf {
        self.dir.path().join("clone")
    }

    /// Whether the clone's object store has the blob of `path` at HEAD, without fetching it.
    pub fn has_blob(&self, path: &str) -> bool {
        let oid = git(&self.path(), &["rev-parse", &format!("HEAD:{path}")]);
        cigen::git::command(&self.path())
            .args(["cat-file", "-e", oid.trim()])
            .status()
            .unwrap()
            .success()
    }
}
