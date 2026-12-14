//! `artifacts:` that CircleCI hands to no job: `cigen generate` warns
//! (`CIRCLECI_ARTIFACTS_HANDED_TO_NO_JOB`) and names why, as on GitHub. A job that needs the
//! producer runs without its outputs, so the producer must run whenever the job does.

mod support;

use support::fixture_repo::FixtureRepo;

const CODE: &str = "CIRCLECI_ARTIFACTS_HANDED_TO_NO_JOB";

/// `build` (with `build_extra` under it) makes `dist`; `test` (with `test_extra`) needs it.
fn generated(build_extra: &str, test_extra: &str, more: &str) -> String {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        &format!(
            "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      \
             build:\n        image: cimg/base:current\n        inputs: ['src/**']\n        artifacts: [{{path: dist}}]\n{build_extra}        steps:\n          - run: mkdir -p dist && cp src/app.txt dist/\n      \
             test:\n        inputs: ['tests/**']\n{test_extra}        steps:\n          - run: cat dist/app.txt\n{more}"
        ),
    )
    .write("src/app.txt", "one\n");
    let output = support::cigen()
        .arg("generate")
        .current_dir(repo.path())
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.status.success(), "{text}");
    text
}

const DOCKER: &str = "        image: cimg/base:current\n        needs: [build]\n";

#[test]
fn a_docker_consumer_of_a_docker_producer_gets_no_warning() {
    let text = generated("", DOCKER, "");
    assert!(!text.contains(CODE), "{text}");
}

#[test]
fn a_machine_consumer_is_warned_it_runs_without_the_outputs() {
    let text = generated(
        "",
        "        needs: [build]\n        circleci:\n          machine:\n            image: ubuntu-2204:current\n",
        "",
    );
    assert!(text.contains(CODE), "{text}");
    assert!(
        text.contains("job `test` needs `build`, which lists `artifacts:`, but it doesn't run in a Docker image on CircleCI's cloud"),
        "{text}"
    );
}

#[test]
fn a_producer_with_parallelism_is_warned_it_hands_nothing_on() {
    let text = generated("        circleci:\n          parallelism: 3\n", DOCKER, "");
    assert!(
        text.contains("job `build` lists `artifacts:`, but it has `parallelism`"),
        "{text}"
    );
}

#[test]
fn a_producer_on_a_self_hosted_runner_is_warned_it_hands_nothing_on() {
    let text = generated(
        "        circleci:\n          resource_class: acme/runners\n",
        DOCKER,
        "",
    );
    assert!(
        text.contains("job `build` lists `artifacts:`, but it doesn't run in a Docker image on CircleCI's cloud"),
        "{text}"
    );
}

#[test]
fn a_consumer_behind_an_approval_job_is_warned() {
    let text = generated(
        "",
        "        image: cimg/base:current\n        needs: [hold]\n",
        "      hold:\n        circleci: { type: approval }\n        needs: [build]\n",
    );
    assert!(
        text.contains(
            "job `test` reaches `build`, which lists `artifacts:`, through approval job `hold`"
        ),
        "{text}"
    );
}

/// A job that needs the producer as well as the approval takes its outputs directly.
#[test]
fn a_consumer_that_needs_the_producer_beside_an_approval_job_is_not_warned() {
    let text = generated(
        "",
        "        image: cimg/base:current\n        needs: [hold, build]\n",
        "      hold:\n        circleci: { type: approval }\n        needs: [build]\n",
    );
    assert!(!text.contains("job `test` reaches `build`"), "{text}");
}

/// An `after:` edge to the producer hands nothing on, so the job beside an approval job is
/// still warned.
#[test]
fn a_consumer_only_after_the_producer_beside_an_approval_job_is_warned() {
    let text = generated(
        "",
        "        image: cimg/base:current\n        needs: [hold]\n        after: [build]\n",
        "      hold:\n        circleci: { type: approval }\n        needs: [build]\n",
    );
    assert!(text.contains("job `test` reaches `build`"), "{text}");
}
