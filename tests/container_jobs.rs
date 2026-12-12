//! Jobs in a container on GitHub Actions. A run step with no `shell:` runs `sh` in the
//! container, and `shell: bash` fails there when the image has no bash (alpine, busybox), so
//! cigen's steps and its modules' steps in a container job keep GitHub's default.

mod support;

use support::FakeRustup;

use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

fn fixture(image: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!(
                "image: {image}\nmodules:\n  - rust: {{ toolchain: stable }}\ninputs: \"src/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: cargo test\n"
            ),
        )
        .write("Cargo.toml", "[package]\nname = \"fixture\"\n")
        .write("Cargo.lock", "version = 4\n")
        .write("src/lib.rs", "pub fn one() {}\n")
        .generate();
    repo
}

fn run_step_shells(repo: &FixtureRepo) -> Vec<Option<String>> {
    let workflow: serde_yaml::Value =
        serde_yaml::from_str(&std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap())
            .unwrap();
    workflow["jobs"]["test"]["steps"]
        .as_sequence()
        .unwrap()
        .iter()
        .filter(|step| step.get("run").is_some())
        .map(|step| {
            step.get("shell")
                .and_then(|s| s.as_str())
                .map(str::to_string)
        })
        .collect()
}

#[test]
fn a_container_jobs_generated_steps_say_no_shell() {
    // The skip steps run inside cigen's skip actions (`shell: sh`, which a container runs as
    // its own `sh`); the job's own run steps say nothing.
    let container = run_step_shells(&fixture("rust:1.90-alpine"));
    assert!(container.len() >= 2, "{container:?}");
    assert!(container.iter().all(Option::is_none), "{container:?}");

    let runner = run_step_shells(&fixture("ubuntu-latest"));
    let bash = runner
        .iter()
        .filter(|s| s.as_deref() == Some("bash"))
        .count();
    // Every step but the job's own, which says nothing.
    assert_eq!(bash, runner.len() - 1, "{runner:?}");
}

#[test]
fn a_container_job_skips_and_its_digest_matches_what_it_runs() {
    let repo = fixture("rust:1.90-alpine");
    let mut sim = simulator(&repo);
    sim.stub_action("Swatinem/rust-cache", [])
        .fake_rustup()
        .provide_command("cargo", "echo \"cargo $*\"\n")
        .unwrap();
    let sha = repo.commit("initial");
    let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(tests_ran(&first), "{first}");
    assert!(
        !first
            .to_string()
            .contains("was generated with modules digest"),
        "the generated digest must be the one cigen hash computes\n{first}"
    );
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
}

/// A container job's hash step runs under the image's `sh` with no `shell:`, so it's POSIX
/// (#345): `set -o pipefail` fails on a dash older than Debian's 0.5.12-7 (bookworm, Ubuntu
/// 22.04 and 24.04) with "set: Illegal option -o pipefail", before the job runs anything.
#[test]
fn a_container_jobs_hash_step_is_posix_sh() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "image: debian:bookworm\ninputs: \"src/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: sh src/test.sh\n",
        )
        .write("src/test.sh", "true\n")
        .generate();
    let workflow: serde_yaml::Value =
        serde_yaml::from_str(&std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap())
            .unwrap();
    // The job runs it inside cigen's skip-start action, with the job's arguments as an input.
    let start = workflow["jobs"]["test"]["steps"]
        .as_sequence()
        .unwrap()
        .iter()
        .find(|step| step["id"].as_str() == Some("cigen"))
        .unwrap_or_else(|| panic!("{workflow:?}"));
    assert_eq!(
        start["with"]["hash-args"].as_str(),
        Some("--job test --base-dir . --definition-digest 78ee67ca03fb406e")
    );
    let step = support::skip_actions::hash_step(repo.path(), &workflow, "test");
    let script = step["run"].as_str().unwrap();
    assert!(script.starts_with("set -eu\n"), "{script}");
    assert!(!script.contains("pipefail"), "{script}");
    let action =
        std::fs::read_to_string(repo.path().join(".github/cigen/skip-start/action.yml")).unwrap();
    assert!(
        action
            .contains("    - name: Compute source hash\n      id: compute_hash\n      shell: sh\n"),
        "{action}"
    );
}
