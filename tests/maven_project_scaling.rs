//! A Maven project's poms are read for every job that lists the `java` module, each job's
//! module loaded several times over. On a project of 183 poms and 72 java jobs, `cigen plan` ran
//! a `git ls-files` for every pom of every load (no snapshot of the tree was open while it loaded
//! the config), and took more than 15 minutes; `generate` and `explain` parsed each pom, and each
//! pom's chain of parents, again for every load. These tests count git calls rather than timing
//! runs, so a busy machine can't fail them: with the same jobs, each pom a project adds may add
//! one git call (the hash lists each pom the module hashes, once), never one per job.

#![cfg(unix)]

mod support;

use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use support::fixture_repo::FixtureRepo;

const JOBS: usize = 6;
const FEW: usize = 4;
const MANY: usize = 40;

/// A project of `JOBS` jobs listing the `java` module, built by a root pom with `modules` modules,
/// each taking its groupId from a property of the root through its parent.
fn project(modules: usize) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(".cigen/workflows/ci/config.yml", "skip: planner\n")
        .write(".java-version", "21\n")
        .write("mvnw", "#!/bin/sh\nexec mvn \"$@\"\n")
        .write(
            "pom.xml",
            &format!(
                "<project><groupId>${{group}}</groupId><artifactId>root</artifactId>\
                 <properties><group>org.example</group></properties><modules>{}</modules></project>\n",
                (0..modules)
                    .map(|index| format!("<module>part{index:03}</module>"))
                    .collect::<String>()
            ),
        );
    for index in 0..modules {
        repo.write(
            &format!("part{index:03}/pom.xml"),
            &format!(
                "<project><parent><groupId>${{group}}</groupId><artifactId>root</artifactId></parent>\
                 <groupId>${{group}}</groupId><artifactId>part{index:03}</artifactId></project>\n"
            ),
        );
    }
    for index in 0..JOBS {
        repo.write(
            &format!(".cigen/workflows/ci/jobs/test_{index:03}.yml"),
            &format!(
                "modules: [java]\ninputs: [\"part{index:03}/**\"]\nsteps:\n  - run: ./mvnw -q test -pl part{index:03}\n"
            ),
        );
    }
    repo.commit("project");
    repo
}

/// The real git on `PATH`.
fn real_git() -> PathBuf {
    let path = std::env::var_os("PATH").expect("PATH is set");
    std::env::split_paths(&path)
        .map(|dir| dir.join("git"))
        .find(|git| git.is_file())
        .expect("git on PATH")
}

/// Runs `cigen <args>` in `repo` with a `git` first on `PATH` that logs each call, and returns
/// the calls cigen (and its provider) made, the repository's path written `<repo>`.
fn git_calls(repo: &FixtureRepo, args: &[&str]) -> Vec<String> {
    let shim = tempfile::tempdir().unwrap();
    let log = shim.path().join("calls");
    let script = format!(
        "#!/bin/sh\necho \"$*\" >> '{}'\nexec '{}' \"$@\"\n",
        log.display(),
        real_git().display()
    );
    let git = shim.path().join("git");
    std::fs::write(&git, script).unwrap();
    std::fs::set_permissions(&git, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = std::env::join_paths(
        std::iter::once(shim.path().to_path_buf())
            .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    // The project's `.java-version` floats on 21: a local release list resolves it, where
    // Adoptium's API would take a minute and the network.
    let releases = tempfile::tempdir().unwrap();
    support::java::publish_temurin(releases.path(), 21, &["21.0.13+9.0.LTS"]);
    support::cigen()
        .args(args)
        .current_dir(repo.path())
        .env("PATH", path)
        .env(
            "CIGEN_TEMURIN_RELEASES_URL",
            format!("file://{}", releases.path().display()),
        )
        .assert()
        .success();
    let repo_path = repo.path().display().to_string();
    std::fs::read_to_string(&log)
        .unwrap_or_default()
        .lines()
        .map(|call| call.replace(&repo_path, "<repo>"))
        .collect()
}

/// Fails if `args` runs git more than once more for each module a project adds, the jobs the
/// same, and names the calls the larger project added.
fn assert_git_calls_linear_in_poms(args: &[&str]) {
    let few = git_calls(&project(FEW), args);
    let many = git_calls(&project(MANY), args);
    if many.len() <= few.len() + (MANY - FEW) {
        return;
    }
    let mut added = many.clone();
    for call in &few {
        if let Some(index) = added.iter().position(|other| other == call) {
            added.remove(index);
        }
    }
    added.truncate(12);
    panic!(
        "`cigen {}` ran git {} times for {} poms and {} for {}; among the added calls:\n{}",
        args.join(" "),
        many.len(),
        MANY + 1,
        few.len(),
        FEW + 1,
        added.join("\n")
    );
}

#[test]
fn plan_runs_git_at_most_once_more_per_pom() {
    assert_git_calls_linear_in_poms(&["plan", "--config", ".cigen"]);
}

#[test]
fn generate_runs_git_at_most_once_more_per_pom() {
    assert_git_calls_linear_in_poms(&["generate", "--config", ".cigen"]);
}

#[test]
fn explain_runs_git_at_most_once_more_per_pom() {
    assert_git_calls_linear_in_poms(&["explain", "test_000", "--config", ".cigen"]);
}
