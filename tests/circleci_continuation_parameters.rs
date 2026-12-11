//! Pipeline parameters reach the continued pipeline unchanged, whatever their text: a string
//! holding a double quote, a newline or a backslash, an empty string, a boolean and an integer.
//! CircleCI passes them on itself; the setup job passing them again failed every pipeline
//! triggered with a value other than the default ("Conflicting pipeline parameters."), and before
//! that, building their JSON inside quotes broke on a quote or a newline.

mod support;

use cigen_mockci::{Event, Outcome, PipelineReport, Simulator};
use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: circleci\ncircleci:\n  parameters:\n    suite:\n      type: string\n      default: quick\n    note:\n      type: string\n      default: ''\n    flag:\n      type: boolean\n      default: false\n    count:\n      type: integer\n      default: 1\n    level:\n      type: enum\n      enum: [low, high]\n      default: low\n";

/// Prints each parameter, as the continued pipeline sees it, between brackets. The strings are
/// read from a quoted heredoc, as the setup job does, since CircleCI sets an empty value under
/// `environment:` to `<nil>`.
const SHOW: &str = "image: cimg/base:current\nsteps:\n  - run: |\n      suite=$(cat \\<<'END'\n      << pipeline.parameters.suite >>\n      END\n      )\n      note=$(cat \\<<'END'\n      << pipeline.parameters.note >>\n      END\n      )\n      printf 'suite=[%s]\\n' \"$suite\"\n      printf 'note=[%s]\\n' \"$note\"\n      echo 'flag=[<< pipeline.parameters.flag >>] count=[<< pipeline.parameters.count >>] level=[<< pipeline.parameters.level >>]'\n";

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
    sim.runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url());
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
        "a trailing newline\n\n",
        "$HOME `date` $(true) CIGEN_PARAMETER_VALUE_END",
        "a\\tb and c:\\\\d",
        "it's {\"json\": 1}",
    ] {
        let report = run(&repo, &sha, serde_json::json!({ "suite": suite }));
        assert_eq!(report.parameters["suite"], suite, "{report}");
        assert!(
            // The job's `$(...)` drops trailing newlines; the parameters above keep them.
            log(&report).contains(&format!("suite=[{}]", suite.trim_end_matches('\n'))),
            "{report}"
        );
    }
}

#[test]
fn empty_strings_booleans_integers_and_enums_arrive_unchanged() {
    let (repo, sha) = fixture();
    let report = run(&repo, &sha, serde_json::json!({}));
    // An empty string stays empty, never CircleCI's `<nil>` for an empty value under
    // `environment:`.
    assert_eq!(report.parameters["note"], "", "{report}");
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
    assert_eq!(report.parameters["note"], "", "{report}");
    assert_eq!(report.parameters["count"], "42", "{report}");
    assert!(
        log(&report).contains("note=[]")
            && log(&report).contains("flag=[true] count=[42] level=[high]"),
        "{report}"
    );
}

/// A value holding a line that could end its heredoc (the delimiter #125 first used, or a guess
/// at today's) arrives intact and runs nothing: the delimiter ends with the pipeline's id,
/// which the value's author can't know.
#[test]
fn a_value_holding_a_delimiter_line_arrives_intact_and_runs_nothing() {
    let (repo, sha) = fixture();
    for line in [
        "CIGEN_PARAMETER_VALUE_END_5f0c2a9e",
        "CIGEN_PARAMETER_VALUE_END_",
        "CIGEN_PARAMETER_VALUE_END_<< pipeline.id >>",
    ] {
        let suite = format!("harmless\n{line}\necho INJECTED >&2; touch PWNED\ncat <<'{line}'");
        let report = run(&repo, &sha, serde_json::json!({ "suite": suite }));
        assert_eq!(report.parameters["suite"], suite, "{report}");
        let setup: String = report
            .job("setup")
            .steps
            .iter()
            .map(|step| step.log.as_str())
            .collect();
        // The value itself shows in the continuation's log; a line of its own would be the
        // injected `echo` running.
        assert!(
            !setup.lines().any(|line| line.trim() == "INJECTED"),
            "{report}"
        );
    }
}

#[test]
fn a_parameter_name_that_cant_be_quoted_safely_is_a_generate_error() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: circleci\ncircleci:\n  parameters:\n    \"it's\":\n      type: string\n      default: x\n",
    )
    .write(".cigen/workflows/ci/jobs/show.yml", "image: cimg/base:current\nsteps:\n  - run: echo hi\n");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["generate", "--config", ".cigen"])
        .output()
        .unwrap();
    assert!(!output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("it's") && stderr.contains("letters, digits"),
        "{stderr}"
    );
}
