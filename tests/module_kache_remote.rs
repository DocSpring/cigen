//! The kache module's S3-compatible remote on GitHub, end to end in mockci. The repository's
//! secrets hold read-only keys and the `kache-write` environment's hold write keys: only a push
//! to `save_branch` names the environment and saves, so no other run (a pull request, a
//! `pull_request_target` or `workflow_run` on `main`'s ref, another branch) gets the write keys.
//! A fork's pull request gets no keys and still goes green. A change to the remote reruns the job.

mod support;

use support::FakeRustup;

use cigen_mockci::{Event, Outcome, RunReport, Simulator};
use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

const ACTION: &str = "kunobi-ninja/kache-action";
const SETUP: &str = "Set up kache";

fn job(remote: &str) -> String {
    format!(
        "modules:\n  - rust\n  - kache: {{ remote: {remote} }}\ninputs: \"src/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: cargo test\n"
    )
}

const REMOTE: &str = "{ bucket: build-cache, region: auto }";

fn fixture() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci.yml",
            "github:\n  on:\n    push: {}\n    pull_request: {}\n    pull_request_target: {}\n    \
             workflow_run: {}\n    schedule: [{ cron: '0 0 * * *' }]\n",
        )
        .write(".cigen/workflows/ci/jobs/test.yml", &job(REMOTE))
        .write("Cargo.toml", "[package]\nname = \"fixture\"\n")
        .write("Cargo.lock", "version = 4\n")
        .write("src/lib.rs", "pub fn one() {}\n")
        .generate();
    repo
}

fn kache_simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = simulator(repo);
    sim.stub_action("Swatinem/rust-cache", [])
        .stub_action(ACTION, [])
        .fake_rustup()
        .provide_command("cargo", "echo \"cargo $*\"\n")
        .unwrap();
    sim.secret("KACHE_S3_ACCESS_KEY", "read-id")
        .secret("KACHE_S3_SECRET_KEY", "read-secret")
        .environment_secret("kache-write", "KACHE_S3_ACCESS_KEY", "write-id")
        .environment_secret("kache-write", "KACHE_S3_SECRET_KEY", "write-secret");
    sim
}

/// What the kache action was given for `input`, from the stub's log.
fn input(run: &RunReport, name: &str) -> String {
    let log = &run.job("test").step(SETUP).log;
    let prefix = format!("with.{name}: ");
    log.lines()
        .find_map(|line| line.strip_prefix(&prefix))
        .unwrap_or_else(|| panic!("no `{name}` input\n{run}"))
        .to_string()
}

/// (environment, access key, secret key, save-cache) the job ran with.
fn credentials(run: &RunReport) -> (Option<String>, String, String, String) {
    assert!(run.triggered, "{run}");
    assert_eq!(run.job("test").result, Outcome::Success, "{run}");
    (
        run.job("test").environment.clone(),
        input(run, "s3-access-key-id"),
        input(run, "s3-secret-access-key"),
        input(run, "save-cache"),
    )
}

fn reader() -> (Option<String>, String, String, String) {
    (None, "read-id".into(), "read-secret".into(), "false".into())
}

#[test]
fn only_a_push_to_the_save_branch_gets_the_write_keys() {
    let repo = fixture();
    let sha = repo.commit("initial");
    let on = |name: &str, branch: &str| Event::OnBranch {
        name: name.into(),
        branch: branch.into(),
        sha: sha.clone(),
    };
    let writer = (
        Some("kache-write".to_string()),
        "write-id".to_string(),
        "write-secret".to_string(),
        "true".to_string(),
    );
    for (event, expected) in [
        (push(&sha), writer),
        (
            Event::Push {
                branch: "feature".into(),
                sha: sha.clone(),
            },
            reader(),
        ),
        (
            Event::PullRequest {
                number: 1,
                head: "feature".into(),
                base: "main".into(),
                sha: sha.clone(),
            },
            reader(),
        ),
        // On `main`'s ref with its secrets, but can build a pull request's code.
        (on("pull_request_target", "main"), reader()),
        (on("workflow_run", "main"), reader()),
        // Trusted for pass records, but kache writes only on a protected branch's push.
        (on("schedule", "main"), reader()),
    ] {
        // A fresh simulator each time, so every run does the job's work.
        let mut sim = kache_simulator(&repo);
        let run = sim.run(WORKFLOW, &event).unwrap();
        assert_eq!(credentials(&run), expected, "{event:?}\n{run}");
    }
}

/// A fork's pull request gets no secrets: the action is given no keys, and the job still runs
/// and goes green. (The real kache-action warns and compiles from the local store: seen on
/// GitHub, cigen-dev/kache-env-probe run 47546197708.)
#[test]
fn a_forks_pull_request_gets_no_keys_and_still_goes_green() {
    let repo = fixture();
    let sha = repo.commit("initial");
    let mut sim = kache_simulator(&repo);
    sim.fork_pull_requests(true);
    let run = sim
        .run(
            WORKFLOW,
            &Event::PullRequest {
                number: 2,
                head: "fork/feature".into(),
                base: "main".into(),
                sha,
            },
        )
        .unwrap();
    assert_eq!(
        credentials(&run),
        (None, String::new(), String::new(), "false".into())
    );
    assert!(run.job("test").ran("Run tests"), "{run}");
}

#[test]
fn a_change_to_the_remote_reruns_the_job() {
    let repo = fixture();
    let mut sim = kache_simulator(&repo);
    assert!(tests_ran(
        &sim.run(WORKFLOW, &push(&repo.commit("initial"))).unwrap()
    ));
    assert!(!tests_ran(
        &sim.run(WORKFLOW, &push(&repo.commit("same"))).unwrap()
    ));
    for remote in [
        "{ bucket: other-cache, region: auto }",
        "{ bucket: other-cache, region: auto, endpoint: 'https://s3.example.com' }",
        "{ bucket: other-cache, region: auto, endpoint: 'https://s3.example.com', prefix: p }",
    ] {
        repo.write(".cigen/workflows/ci/jobs/test.yml", &job(remote))
            .generate();
        let run = sim.run(WORKFLOW, &push(&repo.commit(remote))).unwrap();
        assert!(tests_ran(&run), "{remote}\n{run}");
    }
}

/// The module sets the job's `environment`, so a job that sets its own is refused rather than
/// one of them silently lost.
#[test]
fn a_job_with_its_own_environment_is_refused() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!("github:\n  environment: production\n{}", job(REMOTE)),
        )
        .write("Cargo.toml", "[package]\nname = \"fixture\"\n");
    let output = support::cigen()
        .args(["generate", "--config", ".cigen"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains(
            "the module sets the GitHub job's `environment`, and the job already sets it"
        ),
        "{stderr}"
    );
}
