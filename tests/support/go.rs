//! The `go` module's fixtures: a Go module tested with `modules: [go]`, a fake `go` (mockci runs
//! steps on the host), and Go's release list in a local file.

use super::fixture_repo::FixtureRepo;
use super::skip::simulator;
use cigen_mockci::Simulator;
use std::path::Path;

pub const DOWNLOAD: &str = "Download Go modules";

/// The job: the `go` module with `params` (YAML after `go`, such as `: { cache: false }`), and
/// `extra` config lines (`toolchains: [go]\n`).
pub fn job_with(params: &str, extra: &str) -> String {
    format!(
        "image: ubuntu-latest\nmodules:\n  - go{params}\ninputs: \"src/**\"\n{extra}steps:\n  - run:\n      name: Run tests\n      command: go test ./...\n"
    )
}

pub fn job(params: &str) -> String {
    job_with(params, "")
}

/// A Go module whose `go.mod` says `go 1.23`, with a `go.sum` and a source file, not generated.
pub fn files(params: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(".cigen/workflows/ci/jobs/test.yml", &job(params))
        .write("go.mod", "module example.com/demo\n\ngo 1.23\n")
        .write("go.sum", "example.com/dep v1.0.0 h1:abc=\n")
        .write("src/demo.go", "package demo\n");
    repo
}

pub fn fixture(params: &str) -> FixtureRepo {
    let repo = files(params);
    repo.generate();
    repo
}

/// Writes Go's release list (`?mode=json&include=all`) to `releases.json` in `dir`, listing
/// `versions` (`go1.23.4`), newest first; a name with `rc` or `beta` is unstable.
pub fn publish_go(dir: &Path, versions: &[&str]) {
    let entries: Vec<serde_json::Value> = versions
        .iter()
        .map(|version| {
            serde_json::json!({
                "version": version,
                "stable": !version.contains("rc") && !version.contains("beta"),
                "files": [],
            })
        })
        .collect();
    std::fs::write(
        dir.join("releases.json"),
        serde_json::to_string(&entries).unwrap(),
    )
    .unwrap();
}

/// The variable that points cigen at the release list in `dir`.
pub fn releases_env(dir: &Path) -> (&'static str, String) {
    (
        "CIGEN_GO_RELEASES_URL",
        format!("file://{}", dir.join("releases.json").display()),
    )
}

/// A release list for a simulator, listing Go 1.24.1 and 1.23.4, in a directory kept alive by
/// the returned guard.
pub fn releases(sim: &mut Simulator) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    publish_go(dir.path(), &["go1.24.1", "go1.24rc1", "go1.23.4"]);
    let (name, value) = releases_env(dir.path());
    sim.runner_env(name, &value);
    dir
}

/// A simulator with setup-go stubbed (it says it installed 1.23.4) and a fake `go` that says
/// what it was asked to do.
pub fn github_simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = simulator(repo);
    sim.stub_action("actions/setup-go", [("go-version", "1.23.4")]);
    sim.provide_command("go", "echo \"go $*\"\n").unwrap();
    sim
}

/// `cigen hash --job test` in `repo`, resolving against a release list with `versions`.
pub fn hash_with(repo: &FixtureRepo, versions: &[&str]) -> String {
    let dir = tempfile::tempdir().unwrap();
    publish_go(dir.path(), versions);
    let (name, value) = releases_env(dir.path());
    let output = super::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .env(name, value)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

pub fn hash_in(repo: &FixtureRepo) -> String {
    hash_with(repo, &["go1.24.1", "go1.23.4"])
}

/// Generates and commits `repo`, hashes, applies `change`, commits, and asserts the hash moved
/// and holds still when hashed again.
pub fn moves(label: &str, repo: &FixtureRepo, change: &dyn Fn(&FixtureRepo)) {
    repo.generate();
    repo.commit("initial");
    let before = hash_in(repo);
    assert_eq!(before, hash_in(repo), "{label}: the hash must be stable");
    change(repo);
    repo.generate();
    repo.commit(label);
    let after = hash_in(repo);
    assert_ne!(before, after, "{label} must move the hash");
    assert_eq!(after, hash_in(repo), "{label}: the new hash must be stable");
}
