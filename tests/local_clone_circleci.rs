//! `local_clone:` on CircleCI: the generated Prepare and Verify, and cigen's shallow checkout
//! between them, run as a job runs them against real git. A "server" is a bare repository behind a
//! `file://` URL. Each job starts in a new working directory, as a CircleCI job does. Whatever the
//! mirror holds, a job ends at exactly `$CIRCLE_SHA1` or fails.

mod support;
#[path = "local_clone/world.rs"]
mod world;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use support::fixture_repo::FixtureRepo;
use world::{git, try_git};

/// The steps a job with `local_clone` runs: Prepare's and Verify's commands, with their scripts
/// in the environment, and the shallow checkout's script with its parameters filled in.
struct Scripts {
    prepare: (String, String),
    verify: (String, String),
    checkout: String,
}

fn scripts() -> Scripts {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: circleci\ncircleci:\n  checkout: { shallow: true }\nlocal_clone: /var/cache/cigen-git\n\
         workflows:\n  ci:\n    jobs:\n      test:\n        image: cimg/base:current\n        \
         steps:\n          - run: make test\n",
    )
    .generate();
    let text = std::fs::read_to_string(repo.path().join(".circleci/main.yml")).unwrap();
    let main: serde_yaml::Value = serde_yaml::from_str(&text).unwrap();
    let steps = main["jobs"]["test"]["steps"].as_sequence().unwrap();
    let checkout = (0..steps.len())
        .find(|&at| {
            steps[at].get("cigen_shallow_checkout").is_some()
                || steps[at] == "cigen_shallow_checkout"
        })
        .unwrap_or_else(|| panic!("no checkout in {text}"));
    assert!(
        steps[checkout - 1]
            .get("cigen_local_clone_prepare")
            .is_some(),
        "{text}"
    );
    assert_eq!(
        steps[checkout - 1]["cigen_local_clone_prepare"]["mirrors"],
        "/var/cache/cigen-git"
    );
    assert_eq!(steps[checkout + 1], "cigen_local_clone_verify", "{text}");
    let run = |command: &str| {
        let run = &main["commands"][command]["steps"][0]["run"];
        let environment = run["environment"].as_mapping().unwrap();
        let (_, script) = environment
            .iter()
            .find(|(name, _)| {
                name.as_str().unwrap().ends_with("_PREPARE")
                    || name.as_str().unwrap().ends_with("_VERIFY")
            })
            .unwrap();
        (
            script.as_str().unwrap().to_string(),
            run["command"].as_str().unwrap().to_string(),
        )
    };
    // The checkout's script, with each `<< parameters.NAME >>` as its default
    let command = &main["commands"]["cigen_shallow_checkout"];
    let mut checkout = command["steps"][0]["run"]["command"]
        .as_str()
        .unwrap()
        .to_string();
    for (name, parameter) in command["parameters"].as_mapping().unwrap() {
        let value = match &parameter["default"] {
            serde_yaml::Value::String(text) => text.clone(),
            other => serde_yaml::to_string(other).unwrap().trim().to_string(),
        };
        checkout = checkout.replace(
            &format!("<< parameters.{} >>", name.as_str().unwrap()),
            &value,
        );
    }
    assert!(!checkout.contains("<<"), "{checkout}");
    Scripts {
        prepare: run("cigen_local_clone_prepare"),
        verify: run("cigen_local_clone_verify"),
        checkout,
    }
}

struct World {
    _dir: tempfile::TempDir,
    root: PathBuf,
    scripts: Scripts,
    jobs: std::cell::Cell<u32>,
}

impl World {
    fn new() -> Option<Self> {
        if !Command::new("sh")
            .args(["-c", "command -v flock && command -v ssh"])
            .output()
            .is_ok_and(|o| o.status.success())
        {
            eprintln!("no flock or ssh here: nothing to check");
            return None;
        }
        let scripts = scripts();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        for folder in ["server/owner", "author", "home", "mirrors"] {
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
        git(&author, &["remote", "add", "origin", &url(&root)]);
        Some(Self {
            _dir: dir,
            root,
            scripts,
            jobs: std::cell::Cell::new(0),
        })
    }

    fn mirror(&self) -> PathBuf {
        self.root.join("mirrors/owner/repo.git")
    }

    /// A commit on `branch` holding `files`, pushed to the server. Returns its sha.
    fn commit(&self, branch: &str, files: &[(&str, &str)]) -> String {
        let author = self.root.join("author");
        if try_git(&author, &["rev-parse", "--verify", "-q", "HEAD"]) {
            git(&author, &["checkout", "-q", "-B", branch]);
        } else {
            git(&author, &["checkout", "-q", "--orphan", branch]);
        }
        for (path, text) in files {
            std::fs::write(author.join(path), text).unwrap();
        }
        git(&author, &["add", "-A"]);
        git(&author, &["commit", "-q", "-m", branch]);
        git(&author, &["push", "-q", "-f", "origin", branch]);
        git(&author, &["rev-parse", "HEAD"])
    }

    /// A new job's working directory.
    fn new_workspace(&self) -> PathBuf {
        self.jobs.set(self.jobs.get() + 1);
        let workspace = self.root.join(format!("job{}", self.jobs.get()));
        std::fs::create_dir_all(&workspace).unwrap();
        workspace
    }

    /// Runs `command` as a step of a job in `workspace` at `sha` on `branch`, with `script` in
    /// `variable` (a command's environment), and `extra` variables.
    fn step(
        &self,
        workspace: &Path,
        sha: &str,
        branch: &str,
        command: &str,
        script: Option<(&str, &str)>,
        extra: &[(&str, String)],
    ) -> Output {
        let mut run = Command::new("bash");
        run.args(["--noprofile", "--norc", "-eo", "pipefail", "-c", command])
            .env_clear()
            .env("PATH", std::env::var("PATH").unwrap())
            .env("HOME", self.root.join("home"))
            .env("BASH_ENV", self.root.join("bash_env"))
            .env("CIRCLE_WORKING_DIRECTORY", workspace)
            .env("CIRCLE_PROJECT_USERNAME", "owner")
            .env("CIRCLE_PROJECT_REPONAME", "repo")
            .env("CIRCLE_REPOSITORY_URL", url(&self.root))
            .env("CIRCLE_SHA1", sha)
            .env("CIRCLE_BRANCH", branch)
            .env("CIGEN_LOCAL_CLONE", self.root.join("mirrors"))
            .env("CIGEN_LOCAL_CLONE_TIMEOUT", "20")
            .current_dir(workspace);
        if let Some((variable, text)) = script {
            run.env(variable, text);
        }
        for (name, value) in extra {
            run.env(name, value);
        }
        run.output().unwrap()
    }

    fn prepare(&self, workspace: &Path, sha: &str, extra: &[(&str, String)]) -> String {
        let (script, command) = &self.scripts.prepare;
        let output = self.step(
            workspace,
            sha,
            "main",
            command,
            Some(("CIGEN_LOCAL_CLONE_PREPARE", script)),
            extra,
        );
        assert!(output.status.success(), "Prepare failed: {output:?}");
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    fn checkout(&self, workspace: &Path, sha: &str) {
        let output = self.step(workspace, sha, "main", &self.scripts.checkout, None, &[]);
        assert!(output.status.success(), "the checkout failed: {output:?}");
    }

    fn verify(&self, workspace: &Path, sha: &str) -> Output {
        let (script, command) = &self.scripts.verify;
        self.step(
            workspace,
            sha,
            "main",
            command,
            Some(("CIGEN_LOCAL_CLONE_VERIFY", script)),
            &[],
        )
    }

    /// A job at `sha` in a new working directory: Prepare, the checkout, then Verify, which must
    /// pass. Returns the workspace and what Prepare printed.
    fn job(&self, sha: &str, extra: &[(&str, String)]) -> (PathBuf, String) {
        let workspace = self.new_workspace();
        let said = self.prepare(&workspace, sha, extra);
        self.checkout(&workspace, sha);
        let verified = self.verify(&workspace, sha);
        assert!(verified.status.success(), "Verify failed: {verified:?}");
        assert_eq!(git(&workspace, &["rev-parse", "HEAD"]), sha);
        (workspace, said)
    }
}

fn url(root: &Path) -> String {
    format!("file://{}/owner/repo", root.join("server").display())
}

fn borrows(workspace: &Path) -> bool {
    workspace.join(".git/objects/info/alternates").is_file()
}

fn read(workspace: &Path, path: &str) -> String {
    std::fs::read_to_string(workspace.join(path)).unwrap()
}

#[test]
fn the_first_job_creates_the_mirror_and_the_next_borrows_from_it() {
    let Some(world) = World::new() else { return };
    let first = world.commit("main", &[("README.md", "one\n")]);
    let (workspace, said) = world.job(&first, &[]);
    assert!(said.contains("borrows objects"), "{said}");
    assert!(world.mirror().join("objects").is_dir());
    assert!(borrows(&workspace));
    assert_eq!(read(&workspace, "README.md"), "one\n");

    let second = world.commit("main", &[("README.md", "two\n")]);
    let (workspace, said) = world.job(&second, &[]);
    assert!(said.contains("borrows objects"), "{said}");
    assert!(borrows(&workspace));
    assert_eq!(read(&workspace, "README.md"), "two\n");
}

#[test]
fn a_mirror_at_another_commit_still_checks_out_the_pipelines_commit() {
    let Some(world) = World::new() else { return };
    let first = world.commit("main", &[("README.md", "one\n")]);
    world.job(&first, &[]);
    let second = world.commit("main", &[("README.md", "two\n")]);
    world.job(&second, &[]);

    // The mirror ahead of the commit (a rerun of an older one)
    let (workspace, _) = world.job(&first, &[]);
    assert_eq!(read(&workspace, "README.md"), "one\n");

    // The mirror behind it, and unable to fetch: the checkout fetches what the mirror lacks
    let third = world.commit("main", &[("README.md", "three\n")]);
    let (workspace, said) = world.job(
        &third,
        &[("CIRCLE_REPOSITORY_URL", "file:///nowhere".to_string())],
    );
    assert!(said.contains("didn't get"), "{said}");
    assert_eq!(read(&workspace, "README.md"), "three\n");
}

#[test]
fn verify_fails_a_checkout_at_another_commit() {
    let Some(world) = World::new() else { return };
    let first = world.commit("main", &[("README.md", "one\n")]);
    let second = world.commit("main", &[("README.md", "two\n")]);
    let (workspace, _) = world.job(&first, &[]);
    let stale = world.verify(&workspace, &second);
    assert!(!stale.status.success(), "{stale:?}");
    let said = String::from_utf8_lossy(&stale.stdout);
    assert!(
        said.contains(&format!(
            "ERROR: local clone: the checkout is at {first}, not {second}"
        )),
        "{said}"
    );
}

#[test]
fn a_broken_mirror_only_costs_time() {
    let Some(world) = World::new() else { return };
    let first = world.commit("main", &[("README.md", "one\n")]);

    // A mirrors folder that can't be created: the checkout fetches everything, with a warning
    let (workspace, said) = world.job(
        &first,
        &[("CIGEN_LOCAL_CLONE", "/proc/cigen-cannot".to_string())],
    );
    assert!(
        said.contains("so the checkout fetches everything itself"),
        "{said}"
    );
    assert!(!borrows(&workspace));

    // A mirror whose objects are gone is made again
    world.job(&first, &[]);
    std::fs::remove_dir_all(world.mirror().join("objects")).unwrap();
    let (workspace, said) = world.job(&first, &[]);
    assert!(said.contains("borrows objects"), "{said}");
    assert_eq!(read(&workspace, "README.md"), "one\n");

    // A pull request from a fork never touches the mirror
    let (workspace, said) = world.job(&first, &[("CIRCLE_PR_REPONAME", "repo".to_string())]);
    assert!(said.contains("pull request from a fork"), "{said}");
    assert!(!borrows(&workspace));
}

#[test]
fn objects_a_job_borrows_stay_when_their_branch_is_deleted() {
    let Some(world) = World::new() else { return };
    world.commit("main", &[("README.md", "one\n")]);
    let feature = world.commit("feature", &[("README.md", "feature\n")]);
    let (borrower, _) = world.job(&feature, &[]);

    // The branch deleted on the server, and another job's Prepare prunes its ref from the mirror
    git(
        &world.root.join("author"),
        &["push", "-q", "origin", "--delete", "feature"],
    );
    let main = world.commit("main", &[("README.md", "two\n")]);
    world.job(&main, &[]);
    assert!(!try_git(
        &world.mirror(),
        &["rev-parse", "--verify", "-q", "refs/heads/feature"]
    ));

    // The first job still reads every object of its commit through the mirror
    git(&borrower, &["fsck", "--no-dangling", "--connectivity-only"]);
    assert_eq!(git(&borrower, &["show", "HEAD:README.md"]), "feature");
    assert_eq!(git(&world.mirror(), &["config", "gc.auto"]), "0");
}

/// A placed form's `local_clone` replaces the job's own: the `home` form borrows from the runner's
/// mirror, and the job as written, which runs on CircleCI's machines, clones as usual.
#[test]
fn only_the_form_that_sets_it_uses_the_mirror() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &std::fs::read_to_string(
            support::repo_root()
                .join("integration_tests/circleci_placements_local_clone/cigen.yml"),
        )
        .unwrap(),
    )
    .write("src/app.txt", "app\n")
    .write("scripts/place-jobs", "#!/bin/sh\necho test=home\n")
    .generate();
    let text = std::fs::read_to_string(repo.path().join(".circleci/main.yml")).unwrap();
    let main: serde_yaml::Value = serde_yaml::from_str(&text).unwrap();
    let uses = |job: &str| {
        let steps = main["jobs"][job]["steps"].as_sequence().unwrap();
        (
            steps
                .iter()
                .any(|step| step.get("cigen_local_clone_prepare").is_some()),
            steps.iter().any(|step| step == "cigen_local_clone_verify"),
        )
    };
    assert_eq!(uses("test__home"), (true, true), "{text}");
    assert_eq!(uses("test"), (false, false), "{text}");
    assert!(main["commands"].get("cigen_local_clone_prepare").is_some());
}

/// A form's setting is checked like the job's.
#[test]
fn a_forms_setting_is_checked() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &std::fs::read_to_string(
            support::repo_root()
                .join("integration_tests/circleci_placements_local_clone/cigen.yml"),
        )
        .unwrap()
        .replace("local_clone: /cache/git", "local_clone: cache/git"),
    );
    let error = repo.try_generate().unwrap_err();
    assert!(
        error.contains("placements.home.local_clone") && error.contains("isn't an absolute path"),
        "{error}"
    );
}
