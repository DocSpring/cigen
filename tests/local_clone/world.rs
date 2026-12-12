//! The harness the local clone tests share: the generated scripts, a "server" repository behind
//! a `file://` URL, and the commands `actions/checkout` runs.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use crate::support::fixture_repo::FixtureRepo;

/// The generated workflow's Prepare and Verify scripts, after checking the steps sit around the
/// checkout.
pub fn scripts() -> (String, String) {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nlocal_clone: /var/cache/cigen-git\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
         github:\n          runs-on: [self-hosted, linux]\n        steps:\n          - run: make test\n",
    )
    .generate();
    let text = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    let workflow: serde_yaml::Value = serde_yaml::from_str(&text).unwrap();
    let steps = workflow["jobs"]["test"]["steps"].as_sequence().unwrap();
    let name = |at: usize| steps[at]["name"].as_str().unwrap_or_default().to_string();
    let checkout = (0..steps.len())
        .find(|&at| name(at) == "Checkout repository")
        .unwrap_or_else(|| panic!("no checkout in {text}"));
    assert_eq!(name(checkout - 1), "Prepare local clone", "{text}");
    assert_eq!(name(checkout + 1), "Verify checkout", "{text}");
    let prepare = &steps[checkout - 1];
    assert_eq!(prepare["continue-on-error"], serde_yaml::Value::Bool(true));
    assert_eq!(
        prepare["env"]["CIGEN_LOCAL_CLONE"].as_str(),
        Some("/var/cache/cigen-git")
    );
    let env = &workflow["env"];
    (
        env["CIGEN_LOCAL_CLONE_PREPARE"]
            .as_str()
            .unwrap()
            .to_string(),
        env["CIGEN_LOCAL_CLONE_VERIFY"]
            .as_str()
            .unwrap()
            .to_string(),
    )
}

pub fn git(dir: &Path, args: &[&str]) -> String {
    let output = cigen::git::command(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

/// Whether git succeeds, for the steps `actions/checkout` tries and recovers from.
pub fn try_git(dir: &Path, args: &[&str]) -> bool {
    cigen::git::command(dir)
        .args(args)
        .current_dir(dir)
        .output()
        .is_ok_and(|output| output.status.success())
}

pub struct World {
    _dir: tempfile::TempDir,
    pub root: PathBuf,
    prepare: String,
    verify: String,
}

impl World {
    pub fn new() -> Option<Self> {
        if !Command::new("sh")
            .args(["-c", "command -v flock"])
            .output()
            .is_ok_and(|o| o.status.success())
        {
            eprintln!("no flock here: Prepare skips, so there's nothing to check");
            return None;
        }
        let (prepare, verify) = scripts();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        for folder in ["server/owner", "author", "work", "temp", "home", "mirrors"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
        }
        git(
            &root.join("server/owner"),
            &["init", "-q", "--bare", "repo"],
        );
        // GitHub serves any reachable commit by its sha; a bare repository only its tips.
        git(
            &root.join("server/owner/repo"),
            &["config", "uploadpack.allowAnySHA1InWant", "true"],
        );
        let author = root.join("author");
        git(&author, &["init", "-q", "-b", "main"]);
        let url = Self::url_of(&root);
        git(&author, &["remote", "add", "origin", &url]);
        Some(Self {
            _dir: dir,
            root,
            prepare,
            verify,
        })
    }

    pub fn url_of(root: &Path) -> String {
        format!("file://{}/owner/repo", root.join("server").display())
    }

    pub fn url(&self) -> String {
        Self::url_of(&self.root)
    }

    pub fn workspace(&self) -> PathBuf {
        self.root.join("work")
    }

    pub fn mirror(&self) -> PathBuf {
        self.root.join("mirrors/owner/repo.git")
    }

    /// A commit on `branch` holding `files`, pushed to the server. Returns its sha.
    pub fn commit(&self, branch: &str, files: &[(&str, &str)]) -> String {
        let author = self.root.join("author");
        if try_git(&author, &["rev-parse", "--verify", "-q", "HEAD"]) {
            git(&author, &["checkout", "-q", "-B", branch]);
        } else {
            git(&author, &["checkout", "-q", "--orphan", branch]);
        }
        for (path, text) in files {
            let file = author.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, text).unwrap();
        }
        git(&author, &["add", "-A"]);
        git(&author, &["commit", "-q", "-m", branch]);
        git(&author, &["push", "-q", "-f", "origin", branch]);
        git(&author, &["rev-parse", "HEAD"])
    }

    /// Runs one of the scripts as its step does, with `bash -eo pipefail`.
    pub fn step(&self, script: &str, sha: &str, extra: &[(&str, String)]) -> Output {
        let mut command = Command::new("bash");
        command
            .args([
                "--noprofile",
                "--norc",
                "-eo",
                "pipefail",
                "-c",
                "eval \"$S\"",
            ])
            .env_clear()
            .env("PATH", std::env::var("PATH").unwrap())
            .env("HOME", self.root.join("home"))
            .env("S", script)
            .env("RUNNER_OS", "Linux")
            .env("RUNNER_TEMP", self.root.join("temp"))
            .env("GITHUB_WORKSPACE", self.workspace())
            .env("GITHUB_REPOSITORY", "owner/repo")
            .env(
                "GITHUB_SERVER_URL",
                format!("file://{}", self.root.join("server").display()),
            )
            .env("CIGEN_LOCAL_CLONE", self.root.join("mirrors"))
            .env("CIGEN_LOCAL_CLONE_TIMEOUT", "20")
            .env("CIGEN_LOCAL_CLONE_SHA", sha)
            .env("CIGEN_LOCAL_CLONE_TOKEN", "unused")
            .current_dir(&self.root);
        for (name, value) in extra {
            command.env(name, value);
        }
        command.output().unwrap()
    }

    pub fn prepare(&self, sha: &str, extra: &[(&str, String)]) -> String {
        let output = self.step(&self.prepare, sha, extra);
        assert!(output.status.success(), "Prepare failed: {output:?}");
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    pub fn verify(&self, sha: &str) -> Output {
        self.step(&self.verify, sha, &[])
    }

    /// Verify, with `extra` variables.
    pub fn verify_with(&self, sha: &str, extra: &[(&str, String)]) -> Output {
        self.step(&self.verify, sha, extra)
    }

    /// The commands `actions/checkout` runs (v7, `fetch-depth: 1`, `clean: true`): reuse a
    /// workspace whose origin matches after detaching, deleting branches, `clean -ffdx` and
    /// `reset --hard HEAD`, wiping it when any of those fails; then fetch the commit and check
    /// it out on `main`.
    pub fn checkout(&self, sha: &str) {
        self.checkout_at(sha, true);
    }

    /// The checkout with `fetch-depth: 1` (`shallow`), or `0`.
    pub fn checkout_at(&self, sha: &str, shallow: bool) {
        assert!(self.try_checkout_at(sha, shallow), "the checkout failed");
    }

    /// The checkout, or false when its fetch or `checkout` fails (git refusing an object).
    pub fn try_checkout_at(&self, sha: &str, shallow: bool) -> bool {
        let ws = self.workspace();
        let reuse = ws.join(".git").is_dir()
            && cigen::git::command(&ws)
                .args(["config", "--get", "remote.origin.url"])
                .current_dir(&ws)
                .output()
                .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == self.url())
            && (!try_git(&ws, &["symbolic-ref", "-q", "HEAD"])
                || try_git(&ws, &["checkout", "--detach"]))
            && {
                let branches = git(
                    &ws,
                    &["for-each-ref", "--format=%(refname:short)", "refs/heads"],
                );
                branches
                    .lines()
                    .all(|branch| try_git(&ws, &["branch", "-D", branch]))
            }
            && try_git(&ws, &["clean", "-ffdx"])
            && try_git(&ws, &["reset", "--hard", "HEAD"]);
        if !reuse {
            for entry in std::fs::read_dir(&ws).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() && !path.is_symlink() {
                    std::fs::remove_dir_all(&path).unwrap();
                } else {
                    std::fs::remove_file(&path).unwrap();
                }
            }
            git(&ws, &["init", "-q"]);
            git(&ws, &["remote", "add", "origin", &self.url()]);
        }
        let refspec = format!("+{sha}:refs/remotes/origin/main");
        let mut fetch = vec![
            "-c",
            "protocol.version=2",
            "fetch",
            "--no-tags",
            "--prune",
            "--no-recurse-submodules",
        ];
        if shallow {
            fetch.push("--depth=1");
        }
        fetch.extend(["origin", refspec.as_str()]);
        try_git(&ws, &fetch)
            && try_git(
                &ws,
                &[
                    "checkout",
                    "--force",
                    "-B",
                    "main",
                    "refs/remotes/origin/main",
                ],
            )
    }

    /// One job: Prepare, the checkout and Verify, which must pass. Returns Prepare's output.
    pub fn job(&self, sha: &str) -> String {
        let said = self.prepare(sha, &[]);
        self.checkout(sha);
        let verified = self.verify(sha);
        assert!(
            verified.status.success(),
            "Verify failed: {verified:?}\nPrepare: {said}"
        );
        assert_eq!(git(&self.workspace(), &["rev-parse", "HEAD"]), sha);
        said
    }

    pub fn borrows(&self) -> bool {
        std::fs::read_to_string(self.workspace().join(".git/objects/info/alternates"))
            .is_ok_and(|text| text.contains(&*self.mirror().join("objects").to_string_lossy()))
    }

    pub fn read(&self, path: &str) -> String {
        std::fs::read_to_string(self.workspace().join(path)).unwrap()
    }
}

pub const FILES: &[(&str, &str)] = &[
    ("README.md", "one\n"),
    ("src/a file.txt", "spaces\n"),
    ("src/caf\u{e9}.txt", "not ascii\n"),
    ("bin/run", "#!/bin/sh\necho run\n"),
];
