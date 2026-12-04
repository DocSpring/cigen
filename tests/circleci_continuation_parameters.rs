//! The setup job passes the pipeline's parameters on to the continued pipeline unchanged,
//! whatever their text: a string holding a double quote, a newline or a backslash, an empty
//! string, a boolean and an integer. The parameters JSON used to be built by putting each value
//! inside quotes, so a quote or a newline made it invalid and the pipeline never continued, and
//! a backslash arrived as a JSON escape (`a\tb` as a tab).

mod support;

use cigen_mockci::{Event, Outcome, PipelineReport, Simulator};
use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: circleci\ncircleci:\n  parameters:\n    suite:\n      type: string\n      default: quick\n    note:\n      type: string\n      default: ''\n    flag:\n      type: boolean\n      default: false\n    count:\n      type: integer\n      default: 1\n    level:\n      type: enum\n      enum: [low, high]\n      default: low\n";

/// Prints each parameter, as the continued pipeline sees it, between brackets.
const SHOW: &str = "image: cimg/base:current\nenv:\n  SUITE: << pipeline.parameters.suite >>\n  NOTE: << pipeline.parameters.note >>\nsteps:\n  - run: |\n      printf 'suite=[%s]\\n' \"$SUITE\"\n      printf 'note=[%s]\\n' \"$NOTE\"\n      echo 'flag=[<< pipeline.parameters.flag >>] count=[<< pipeline.parameters.count >>] level=[<< pipeline.parameters.level >>]'\n";

fn fixture() -> (FixtureRepo, String) {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", CONFIG)
        .write(".cigen/workflows/ci/jobs/show.yml", SHOW)
        .generate();
    let sha = repo.commit("initial");
    (repo, sha)
}

fn run(repo: &FixtureRepo, sha: &str, given: serde_json::Value) -> PipelineReport {
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());
    let event = Event::Push {
        branch: "main".into(),
        sha: sha.into(),
    };
    let serde_json::Value::Object(parameters) = given else {
        panic!("parameters must be an object")
    };
    let report = sim
        .run_circleci_with(&event, parameters)
        .expect("run the pipeline");
    assert_eq!(report.job("setup").result, Outcome::Success, "{report}");
    assert_eq!(report.job("show").result, Outcome::Success, "{report}");
    report
}

fn log(report: &PipelineReport) -> String {
    report
        .job("show")
        .steps
        .iter()
        .map(|step| step.log.as_str())
        .collect()
}

#[test]
fn strings_with_quotes_newlines_and_backslashes_arrive_unchanged() {
    let (repo, sha) = fixture();
    for suite in [
        "say \"hi\"",
        "two\nlines",
        "a\\tb and c:\\\\d",
        "it's {\"json\": 1}",
    ] {
        let report = run(&repo, &sha, serde_json::json!({ "suite": suite }));
        assert_eq!(report.parameters["suite"], suite, "{report}");
        assert!(
            log(&report).contains(&format!("suite=[{suite}]")),
            "{report}"
        );
    }
}

#[test]
fn empty_strings_booleans_integers_and_enums_arrive_unchanged() {
    let (repo, sha) = fixture();
    let report = run(&repo, &sha, serde_json::json!({}));
    assert!(
        log(&report).contains("suite=[quick]")
            && log(&report).contains("note=[]")
            && log(&report).contains("flag=[false] count=[1] level=[low]"),
        "{report}"
    );

    let report = run(
        &repo,
        &sha,
        serde_json::json!({ "note": "", "flag": true, "count": 42, "level": "high" }),
    );
    assert!(
        log(&report).contains("note=[]")
            && log(&report).contains("flag=[true] count=[42] level=[high]"),
        "{report}"
    );
}
