//! #1116: `circleci step halt` (or `circleci-agent step halt`) ends a CircleCI job as a success
//! and skips every step after it, `when: always` included. cigen's own steps come last in every
//! job, so after a halt the job leaves no marker and `cigen_gate` fails a workflow whose jobs all
//! passed. cigen can't run its steps past a halt, so `cigen validate` warns about a step that
//! calls one.

mod support;

use cigen_mockci::{Event, Outcome, Simulator};
use serde_json::Value as Json;
use support::fixture_repo::FixtureRepo;

const HALT_CODE: &str = "circleci_step_halt";

fn job(halt: &str) -> String {
    format!(
        "image: cimg/base:current\ninputs: \"src/**\"\nsteps:\n  - run:\n      name: End early\n      \
         command: {halt}\n  - run:\n      name: Always\n      command: echo always-ran\n      \
         when: always\n"
    )
}

fn fixture(halt: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: circleci\n")
        .write(".cigen/workflows/ci/jobs/build.yml", &job(halt))
        .write("src/build.sh", "echo building\n");
    repo
}

/// `cigen validate --format json`'s warnings with the halt's code.
fn warnings(repo: &FixtureRepo) -> Vec<String> {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--config", ".cigen", "--format", "json"])
        .output()
        .unwrap();
    let report: Json = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["valid"], true, "{report}");
    report["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|warning| warning["code"] == HALT_CODE)
        .map(|warning| warning["message"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn a_halt_skips_the_gate_marker_so_the_gate_fails() {
    for halt in ["circleci step halt", "circleci-agent step halt"] {
        let repo = fixture(halt);
        repo.generate();
        let mut sim = Simulator::new(repo.path()).expect("start mockci");
        sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());
        sim.runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url());
        let sha = repo.commit("initial");
        let report = sim
            .run_circleci(&Event::Push {
                branch: "main".into(),
                sha,
            })
            .expect("run the pipeline");
        let build = report.job("build");
        assert_eq!(build.result, Outcome::Success, "{halt}\n{report}");
        let ran: Vec<&str> = build.steps.iter().map(|step| step.name.as_str()).collect();
        assert!(!ran.contains(&"Always"), "{halt}: {ran:?}\n{report}");
        assert!(
            !ran.contains(&"Mark job passed for cigen_gate"),
            "{halt}: {ran:?}\n{report}"
        );
        assert_eq!(
            report.job("cigen_gate").result,
            Outcome::Failure,
            "{halt}: the gate finds no marker for `build`\n{report}"
        );
    }
}

#[test]
fn validate_warns_about_either_halt_in_a_step_or_a_command() {
    for halt in [
        "circleci step halt",
        "circleci-agent step halt",
        "'[ -e skip ] && circleci step halt'",
    ] {
        let repo = fixture(halt);
        let found = warnings(&repo);
        assert_eq!(found.len(), 1, "{halt}: {found:?}");
        assert!(found[0].contains("job `build`"), "{}", found[0]);
        assert!(found[0].contains("`End early`"), "{}", found[0]);
        assert!(found[0].contains("`cigen_gate` fails"), "{}", found[0]);
        assert!(found[0].contains("write a file"), "{}", found[0]);
        let named = if halt.contains("circleci-agent") {
            "calls `circleci-agent step halt`"
        } else {
            "calls `circleci step halt`"
        };
        assert!(found[0].contains(named), "{halt}: {}", found[0]);
    }

    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: circleci\n")
        .write(
            ".cigen/commands/finish.yml",
            "description: Ends the job\nsteps:\n  - run: circleci step halt\n",
        )
        .write(
            ".cigen/workflows/ci/jobs/build.yml",
            "image: cimg/base:current\ninputs: \"src/**\"\nsteps:\n  - finish\n",
        )
        .write("src/build.sh", "echo building\n");
    let found = warnings(&repo);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("its command `finish`"), "{}", found[0]);
}

#[test]
fn no_halt_or_no_circleci_means_no_warning() {
    let repo = fixture("sh src/build.sh");
    assert_eq!(warnings(&repo), Vec::<String>::new());

    let repo = fixture("circleci step halt");
    repo.write(".cigen/config.yml", "provider: github\n");
    assert_eq!(warnings(&repo), Vec::<String>::new());
}
