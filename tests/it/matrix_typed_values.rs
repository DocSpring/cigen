//! A cigen `matrix:` value that is a whole value where GitHub reads a type
//! (`continue-on-error: ${{ matrix.xfail }}`) goes in with its YAML type. As the text `'false'`
//! it would be a value GitHub's schema doesn't allow, which must never be a job whose failure is
//! ignored. Values GitHub reads as text (`env`, `name`) stay text. In mockci, the instance with
//! `false` fails on its failing step, and the one with `true` lets it through.

use crate::support;

use cigen_mockci::{Event, Outcome, Simulator};
use serde_yaml::Value;
use support::fixture_repo::FixtureRepo;

const WORKFLOW: &str = ".github/workflows/ci.yml";

#[test]
fn a_whole_matrix_value_keeps_its_type_and_continue_on_error_false_fails_the_job() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "matrix:\n  xfail: [false, true]\n  minutes: [30]\n\
             github:\n  continue-on-error: ${{ matrix.xfail }}\n  timeout-minutes: ${{ matrix.minutes }}\n  \
             env:\n    XFAIL: ${{ matrix.xfail }}\n\
             steps:\n  - run:\n      name: Fails\n      command: exit 1\n      \
             continue-on-error: ${{ matrix.xfail }}\n",
        )
        .generate();
    let text = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
    let workflow: Value = serde_yaml::from_str(&text).unwrap();
    let jobs = workflow["jobs"].as_mapping().unwrap();
    let instance = |xfail: bool| {
        jobs.iter()
            .find(|(_, job)| job["continue-on-error"] == Value::Bool(xfail))
            .map(|(id, _)| id.as_str().unwrap().to_string())
            .unwrap_or_else(|| panic!("no instance with `continue-on-error: {xfail}`\n{text}"))
    };
    let (strict, lenient) = (instance(false), instance(true));
    for (id, xfail) in [(&strict, "false"), (&lenient, "true")] {
        let job = &jobs[id.as_str()];
        assert_eq!(job["timeout-minutes"], Value::from(30), "{text}");
        // GitHub reads `env` as text, so the value stays text there.
        assert_eq!(job["env"]["XFAIL"], Value::from(xfail), "{text}");
        let step = job["steps"]
            .as_sequence()
            .unwrap()
            .iter()
            .find(|step| step["name"] == "Fails")
            .unwrap();
        assert_eq!(
            step["continue-on-error"],
            Value::Bool(xfail == "true"),
            "{text}"
        );
    }

    let sha = repo.commit("initial");
    let mut sim = Simulator::new(repo.path()).unwrap();
    let run = sim
        .run(
            WORKFLOW,
            &Event::Push {
                branch: "main".into(),
                sha,
            },
        )
        .unwrap();
    assert_eq!(run.job(&strict).result, Outcome::Failure, "{run}");
    assert_eq!(run.job(&lenient).result, Outcome::Success, "{run}");
    assert_eq!(run.conclusion, Outcome::Failure, "{run}");
}
