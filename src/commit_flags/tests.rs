use super::decide;
use crate::schema::CigenConfig;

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
    let decision = decide(&config(CONFIG), "Fix a typo", false);
    assert!(decision.set.is_empty() && !decision.rerun);
    let off: Vec<&str> = decision.off.iter().map(String::as_str).collect();
    assert_eq!(off, ["docs", "extra_tests-amd64", "extra_tests-arm64"]);
}

#[test]
fn a_flag_is_a_literal_substring_with_case() {
    let config = config(CONFIG);
    assert!(
        decide(&config, "Speed up [extra] tests", false)
            .set
            .contains("extra")
    );
    assert!(decide(&config, "[EXTRA]", false).set.is_empty());
    // `[` is no pattern: `[extra]` doesn't match `e`.
    assert!(decide(&config, "e", false).set.is_empty());
    let all = decide(&config, "x [run all]", false);
    assert!(all.rerun && all.set.contains("run_all"));
    assert_eq!(
        all.off.iter().map(String::as_str).collect::<Vec<_>>(),
        ["docs"]
    );
}

#[test]
fn a_fork_sets_only_flags_that_allow_forks() {
    let decision = decide(&config(CONFIG), "[run all] [extra] [docs]", true);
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
