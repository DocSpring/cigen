//! A matrix's `settings:` on CircleCI, end to end in mockci: the `arm64` instances wait for a
//! commit flag and run on another resource class, and the `amd64` ones run on every commit. An
//! instance's name and hash are the same whether the flag lets it in or not, so a pass recorded
//! on one pipeline is reused on the next.

mod support;

use cigen_mockci::{CircleciIntegration, Event, Outcome, PipelineReport, Simulator};
use serde_json::json;
use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: circleci
flags:
  weekly: { parameter: weekly }
workflows:
  ci:
    jobs:
      build:
        image: cimg/base:current
        inputs: ['src/**']
        matrix:
          arch: [amd64, arm64]
          settings:
            - for: { arch: arm64 }
              run_if_flag: weekly
              circleci: { resource_class: arm.medium }
        steps:
          - run: { name: Build, command: 'sh src/build.sh ${{ matrix.arch }}' }
      test:
        image: cimg/base:current
        inputs: ['src/**']
        needs: ['build-${{ matrix.arch }}']
        matrix:
          arch: [amd64, arm64]
          settings:
            - { for: { arch: arm64 }, run_if_flag: weekly }
        steps:
          - run: { name: Test, command: 'sh src/build.sh test-${{ matrix.arch }}' }
      manifest:
        image: cimg/base:current
        needs: [build]
        run_if_flag: weekly
        inputs: ['src/**']
        steps:
          - run: { name: Manifest, command: sh src/build.sh manifest }
";

fn fixture() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", CONFIG)
        .write("src/build.sh", "echo \"$1\"\n")
        .generate();
    repo
}

fn simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());
    sim.runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url())
        .runner_env("CIGEN_ACTION_REFS_FILE", &support::action_refs_url())
        .runner_env("CIGEN_ACTION_FILES", &support::action_files_url());
    sim.circleci_integration(CircleciIntegration::GithubApp);
    sim
}

fn push(sim: &mut Simulator, sha: &str, given: serde_json::Value) -> PipelineReport {
    let serde_json::Value::Object(parameters) = given else {
        panic!("parameters must be an object")
    };
    let event = Event::Push {
        branch: "main".into(),
        sha: sha.into(),
    };
    let report = sim
        .run_circleci_with(&event, parameters)
        .expect("run the pipeline");
    assert_eq!(report.job("setup").result, Outcome::Success, "{report}");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Success,
        "{report}"
    );
    report
}

const ARM: [&str; 3] = ["build-arm64", "test-arm64", "manifest"];

#[test]
fn the_gated_instances_run_only_with_their_flag() {
    let repo = fixture();
    let main = std::fs::read_to_string(repo.path().join(".circleci/main.yml")).unwrap();
    let jobs: serde_yaml::Value = serde_yaml::from_str(&main).unwrap();
    assert_eq!(
        jobs["jobs"]["build-arm64"]["resource_class"].as_str(),
        Some("arm.medium"),
        "{main}"
    );
    assert!(
        jobs["jobs"]["build-amd64"]["resource_class"].as_str() != Some("arm.medium"),
        "{main}"
    );

    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    let plain = push(&mut sim, &sha, json!({}));
    assert!(
        plain.ran("build-amd64") && plain.ran("test-amd64"),
        "{plain}"
    );
    for job in ARM {
        assert!(!plain.ran(job), "{job}\n{plain}");
    }

    let weekly = push(&mut sim, &sha, json!({ "weekly": true }));
    for job in ARM {
        assert!(weekly.ran(job), "{job}\n{weekly}");
    }
    // `manifest` runs, and it needs every `build` instance, so `build-amd64` runs again too.
    assert!(weekly.ran("build-amd64"), "{weekly}");
    assert!(!weekly.ran("test-amd64"), "it passed already\n{weekly}");
}

/// An instance's hash doesn't depend on whether its flag let it in: the pass recorded on the
/// first weekly pipeline is reused on the next one, and a change still runs it again.
#[test]
fn a_gated_instance_reuses_its_pass() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    let first = push(&mut sim, &repo.commit("initial"), json!({ "weekly": true }));
    for job in ARM {
        assert!(first.ran(job), "{job}\n{first}");
    }
    let plain = push(&mut sim, &repo.commit("a plain commit"), json!({}));
    assert!(!plain.ran("build-amd64"), "{plain}");

    let again = push(
        &mut sim,
        &repo.commit("nothing changed"),
        json!({ "weekly": true }),
    );
    for job in ARM {
        assert!(!again.ran(job), "{job}\n{again}");
    }

    repo.write("src/build.sh", "echo \"changed $1\"\n");
    let changed = push(
        &mut sim,
        &repo.commit("Change the build"),
        json!({ "weekly": true }),
    );
    for job in ARM {
        assert!(changed.ran(job), "{job}\n{changed}");
    }
}

/// A `${{ matrix.* }}` in a `settings` entry's `circleci:` value gets the instance's value, as
/// anywhere else in the job.
#[test]
fn a_settings_value_reads_the_matrix() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &CONFIG.replace(
            "circleci: { resource_class: arm.medium }",
            "circleci: { resource_class: 'runner-${{ matrix.arch }}' }",
        ),
    )
    .write("src/build.sh", "echo \"$1\"\n")
    .generate();
    let generated: String = ["config.yml", "main.yml", "ungated.yml"]
        .iter()
        .filter_map(|name| std::fs::read_to_string(repo.path().join(".circleci").join(name)).ok())
        .collect();
    assert!(
        generated.contains("resource_class: runner-arm64"),
        "{generated}"
    );
    assert!(!generated.contains("matrix.arch"), "{generated}");
}

fn hash(repo: &FixtureRepo, arch: &str) -> String {
    let entry = format!("{{\"arch\":\"{arch}\"}}");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "build", "--matrix", &entry])
        .output()
        .expect("runs cigen hash");
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).expect("utf-8")
}

/// An entry's `circleci:` keys are in its instances' hashes, so changing them reruns those
/// instances once, and only those.
#[test]
fn a_settings_change_reruns_only_its_instances() {
    let repo = fixture();
    repo.commit("initial");
    let (amd64, arm64) = (hash(&repo, "amd64"), hash(&repo, "arm64"));
    repo.write(
        ".cigen/config.yml",
        &CONFIG.replace("arm.medium", "arm.large"),
    );
    repo.commit("A larger Arm machine");
    assert_eq!(amd64, hash(&repo, "amd64"));
    assert_ne!(arm64, hash(&repo, "arm64"));
}
