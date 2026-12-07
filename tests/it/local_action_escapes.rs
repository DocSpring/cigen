//! Ways a local action reaches repository code outside what cigen hashes, from the review of
//! #169: links in its directory, paths built from its action path, a JavaScript or Docker
//! action's files outside its directory, and a project below the repository's root. Each is
//! hashed or makes the job unhashable, never placed but wrong.

use crate::support;

use std::os::unix::fs::symlink;
use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

const CONFIG: &str = "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        inputs: [\"src/**\"]\n        steps:\n";

const COMPOSITE: &str = "runs:\n  using: composite\n  steps:\n    - run: sh \"$GITHUB_ACTION_PATH/run.sh\"\n      shell: sh\n";

/// `cigen hash --job test` in `dir` of `repo`.
fn hash_in(repo: &FixtureRepo, dir: &str) -> String {
    let output = support::cigen()
        .current_dir(repo.path().join(dir))
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// A repository with the job's `steps`, `files` and `links` (path, target).
fn repo(steps: &str, files: &[(&str, &str)], links: &[(&str, &str)]) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &format!("{CONFIG}{steps}"))
        .write("src/lib.rs", "pub fn one() {}\n");
    for (path, contents) in files {
        repo.write(path, contents);
    }
    for (path, target) in links {
        let path = repo.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        symlink(target, path).unwrap();
    }
    repo.commit("initial");
    repo
}

fn unhashable(repo: &FixtureRepo, what: &str) {
    assert_ne!(
        hash_in(repo, "."),
        hash_in(repo, "."),
        "{what} must make the job unhashable"
    );
}

const USES: &str = "          - uses: ./.github/actions/check\n";

/// A link in the action's directory is hashed by what it reaches, file or directory.
#[test]
fn links_in_an_action_are_hashed_by_what_they_reach() {
    for (link, target, edited) in [
        ("run.sh", "../../../shared/check.sh", "shared/check.sh"),
        ("lib", "../../../shared", "shared/check.sh"),
    ] {
        let link = format!(".github/actions/check/{link}");
        let hash = |script: &str| {
            let mut files = vec![
                (".github/actions/check/action.yml", COMPOSITE),
                (edited, script),
            ];
            // The step runs `run.sh`, which must be a file for the action to hash.
            if !link.ends_with("run.sh") {
                files.push((".github/actions/check/run.sh", "echo run\n"));
            }
            let repo = repo(USES, &files, &[(&link, target)]);
            hash_in(&repo, ".")
        };
        assert_eq!(hash("echo one\n"), hash("echo one\n"), "{link}");
        assert_ne!(hash("echo one\n"), hash("echo two\n"), "{link}");
    }
    let outside = repo(
        USES,
        &[(".github/actions/check/action.yml", COMPOSITE)],
        &[(".github/actions/check/run.sh", "/etc/hostname")],
    );
    unhashable(&outside, "a link out of the repository");
}

/// End to end: the action's script is a link to a shared script, which then fails.
#[test]
fn editing_a_script_an_action_links_to_makes_the_job_run() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "image: ubuntu-latest\ninputs: \"src/**\"\nsteps:\n  - uses: ./.github/actions/check\n  - name: Run tests\n    run: echo testing\n",
        )
        .write(".github/actions/check/action.yml", COMPOSITE)
        .write("shared/check.sh", "echo checking one\n")
        .write("src/lib.rs", "pub fn one() {}\n");
    symlink(
        "../../../shared/check.sh",
        repo.path().join(".github/actions/check/run.sh"),
    )
    .unwrap();
    repo.generate();
    let mut sim = simulator(&repo);
    let first = repo.commit("initial");
    let run = sim.run(WORKFLOW, &push(&first)).unwrap();
    assert!(run.to_string().contains("checking one"), "{run}");
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));

    repo.write("shared/check.sh", "echo checking two; exit 1\n");
    let changed = repo.commit("break the shared script");
    let run = sim.run(WORKFLOW, &push(&changed)).unwrap();
    assert!(
        run.to_string().contains("checking two"),
        "the action ran again: {run}"
    );
}

/// The runner joins `main`, `pre`, `post` and a Dockerfile `image` to the action's directory
/// without bounding them.
#[test]
fn a_script_or_dockerfile_outside_the_action_is_unhashable() {
    for runs in [
        "{using: node20, main: ../../../shared/index.js}",
        "{using: node20, main: index.js, post: ../../../shared/post.js}",
        "{using: docker, image: ../../../shared/Dockerfile}",
    ] {
        let repo = repo(
            USES,
            &[
                (
                    ".github/actions/check/action.yml",
                    &format!("runs: {runs}\n"),
                ),
                (".github/actions/check/index.js", "x\n"),
                ("shared/index.js", "x\n"),
                ("shared/post.js", "x\n"),
                ("shared/Dockerfile", "FROM alpine\n"),
            ],
            &[],
        );
        unhashable(&repo, runs);
    }
    // Inside the directory, every file is hashed (a Docker action's: a JavaScript one's files
    // aren't shell, so it always runs, `tests/it/local_action_allowlist.rs`).
    let hash = |dockerfile: &str| {
        let repo = repo(
            USES,
            &[
                (
                    ".github/actions/check/action.yml",
                    "runs: {using: docker, image: Dockerfile}\n",
                ),
                (".github/actions/check/Dockerfile", dockerfile),
            ],
            &[],
        );
        hash_in(&repo, ".")
    };
    assert_eq!(hash("FROM alpine\n"), hash("FROM alpine\n"));
    assert_ne!(hash("FROM alpine\n"), hash("FROM debian\n"));
}

/// A directory holding only a Dockerfile is an action GitHub builds: it's hashed.
#[test]
fn a_dockerfile_only_action_is_hashed() {
    let hash = |dockerfile: &str| {
        let repo = repo(
            USES,
            &[(".github/actions/check/Dockerfile", dockerfile)],
            &[],
        );
        hash_in(&repo, ".")
    };
    assert_eq!(hash("FROM alpine\n"), hash("FROM alpine\n"));
    assert_ne!(hash("FROM alpine\n"), hash("FROM debian\n"));
}

/// `./` resolves against the workspace, the repository's root, as `$/` does: for a project in
/// `app/`, `./app/x` is the project's `x`, and `./x` is outside the project.
#[test]
fn a_local_action_resolves_against_the_repository_root() {
    let files = |script: &str| {
        let repo = FixtureRepo::new();
        repo.write(
            "app/cigen.yml",
            &format!("{CONFIG}          - uses: ./app/.github/actions/check\n"),
        )
        .write("app/src/lib.rs", "pub fn one() {}\n")
        .write("app/.github/actions/check/action.yml", COMPOSITE)
        .write("app/.github/actions/check/run.sh", script)
        // The same path from the project's root: the runner never uses it.
        .write(".github/actions/check/action.yml", COMPOSITE)
        .write(".github/actions/check/run.sh", "echo root\n");
        repo.commit("initial");
        hash_in(&repo, "app")
    };
    assert_eq!(files("echo one\n"), files("echo one\n"));
    assert_ne!(files("echo one\n"), files("echo two\n"));

    let repo = FixtureRepo::new();
    repo.write(
        "app/cigen.yml",
        &format!("{CONFIG}          - uses: ./.github/actions/check\n"),
    )
    .write("app/src/lib.rs", "pub fn one() {}\n")
    .write("app/.github/actions/check/action.yml", COMPOSITE)
    .write(".github/actions/check/action.yml", COMPOSITE);
    repo.commit("initial");
    assert_ne!(
        hash_in(&repo, "app"),
        hash_in(&repo, "app"),
        "an action outside the project must make the job unhashable"
    );
}

/// `uses` counts only as a step's own key: inside `env:` or `with:` it's data.
#[test]
fn uses_inside_env_or_with_is_data() {
    let steps = "          - run: echo hi\n            env:\n              uses: foo\n          - uses: actions/setup-node@v4\n            with:\n              uses: bar\n";
    let repo = repo(steps, &[], &[]);
    assert_eq!(hash_in(&repo, "."), hash_in(&repo, "."));
}

/// A link that leads nowhere makes the job unhashable, and the warning says so.
#[test]
fn a_dangling_link_says_it_is_dangling() {
    let repo = repo(
        USES,
        &[(".github/actions/check/action.yml", COMPOSITE)],
        &[(".github/actions/check/run.sh", "missing.sh")],
    );
    unhashable(&repo, "a dangling link");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("holds a link that is dangling"), "{stderr}");
}
