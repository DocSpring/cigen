use super::decide;
use crate::schema::CigenConfig;
use std::collections::BTreeSet;

/// No flag set by a pipeline parameter.
fn none() -> BTreeSet<String> {
    BTreeSet::new()
}

fn config(yaml: &str) -> CigenConfig {
    let mut config: CigenConfig = crate::config::from_str(yaml).unwrap();
    crate::orchestrator::expand_instances(&mut config).unwrap();
    config
}

const CONFIG: &str = "provider: circleci
flags:
  run_all: { subject: '[run all]', effect: rerun }
  extra: { subject: '[extra]' }
  docs: { subject: '[docs]', forks: true }
workflows:
  ci:
    jobs:
      build:
        steps: [{ run: make }]
      extra_tests:
        run_if_flag: [extra, run_all]
        matrix: { arch: [amd64, arm64] }
        steps: [{ run: make extra }]
      docs:
        run_if_flag: docs
        steps: [{ run: make docs }]
";

#[test]
fn no_flag_leaves_out_every_gated_job() {
    let decision = decide(&config(CONFIG), "Fix a typo", false, &none());
    assert!(decision.set.is_empty() && !decision.rerun);
    let off: Vec<&str> = decision.off.iter().map(String::as_str).collect();
    assert_eq!(off, ["docs", "extra_tests-amd64", "extra_tests-arm64"]);
    // Every gated job, set or not.
    let all = decide(&config(CONFIG), "[extra] [docs]", false, &none());
    assert!(all.off.is_empty());
    assert_eq!(all.gated, decision.off);
}

#[test]
fn a_flag_is_a_literal_substring_with_case() {
    let config = config(CONFIG);
    assert!(
        decide(&config, "Speed up [extra] tests", false, &none())
            .set
            .contains("extra")
    );
    assert!(decide(&config, "[EXTRA]", false, &none()).set.is_empty());
    // `[` is no pattern: `[extra]` doesn't match `e`.
    assert!(decide(&config, "e", false, &none()).set.is_empty());
    let all = decide(&config, "x [run all]", false, &none());
    assert!(all.rerun && all.set.contains("run_all"));
    assert_eq!(
        all.off.iter().map(String::as_str).collect::<Vec<_>>(),
        ["docs"]
    );
}

#[test]
fn a_fork_sets_only_flags_that_allow_forks() {
    let decision = decide(&config(CONFIG), "[run all] [extra] [docs]", true, &none());
    assert_eq!(
        decision.set.iter().map(String::as_str).collect::<Vec<_>>(),
        ["docs"]
    );
    assert!(!decision.rerun);
    assert_eq!(
        decision
            .ignored
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        ["extra", "run_all"]
    );
    assert_eq!(
        decision.off.iter().map(String::as_str).collect::<Vec<_>>(),
        ["extra_tests-amd64", "extra_tests-arm64"]
    );
}

/// The subject is the message's first line: git's `%s` would join a first paragraph's lines,
/// so a flag on the second line of a message without a blank line would count.
#[test]
fn the_subject_is_the_first_line_of_the_head_commit() {
    let dir = tempfile::tempdir().unwrap();
    let git = |args: &[&str]| {
        let status = crate::git::command(dir.path())
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args(args)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    };
    git(&["init", "-q"]);
    git(&["commit", "-q", "--allow-empty", "-m", "Earlier [extra]"]);
    git(&[
        "commit",
        "-q",
        "--allow-empty",
        "-m",
        "Fix a typo\n[extra] on the second line",
    ]);
    let subject = super::head_subject(dir.path()).unwrap();
    assert_eq!(
        subject, "Fix a typo",
        "only the head commit's first line counts"
    );
    assert!(
        decide(&config(CONFIG), &subject, false, &none())
            .set
            .is_empty()
    );
}

/// A revert's or a merge's subject quotes the original, and a flag in it matches like any
/// other substring: reverting a flagged commit runs its flagged jobs again.
#[test]
fn revert_and_merge_subjects_match_as_substrings() {
    let config = config(CONFIG);
    let revert = decide(&config, "Revert \"Speed up [extra] tests\"", false, &none());
    assert!(revert.set.contains("extra"));
    let merge = decide(
        &config,
        "Merge pull request #7 from a/[docs]-fix",
        false,
        &none(),
    );
    assert!(merge.set.contains("docs"));
}

const PARAMETER_CONFIG: &str = "provider: circleci
flags:
  run_all: { subject: '[run all]', parameter: run_all_jobs }
  weekly: { parameter: weekly }
workflows:
  ci:
    jobs:
      build:
        steps: [{ run: make }]
      arm:
        run_if_flag: [run_all, weekly]
        steps: [{ run: make arm }]
";

/// A flag's pipeline parameter sets it whatever the subject says, a fork's pull request
/// included: whoever started the pipeline set the parameter, not the commit's author. A flag
/// with only a parameter is never set by a subject, an empty one included.
#[test]
fn a_parameter_sets_its_flag() {
    let config = config(PARAMETER_CONFIG);
    let weekly = BTreeSet::from(["weekly".to_string()]);
    let decision = decide(&config, "Fix a typo", true, &weekly);
    assert_eq!(decision.set, weekly);
    assert!(decision.off.is_empty(), "{decision:?}");

    let nothing = decide(&config, "", false, &none());
    assert!(nothing.set.is_empty(), "{nothing:?}");
    assert!(nothing.off.contains("arm"));
    // The subject still sets a flag that has both.
    assert!(
        decide(&config, "[run all]", false, &none())
            .set
            .contains("run_all")
    );
}
