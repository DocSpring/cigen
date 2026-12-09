//! #431: `vouch` goes only beside a `run:` step's `run:`, with a reason in text. Anywhere else
//! it's an error that names the step.

mod support;

use support::fixture_repo::FixtureRepo;

/// The error `validate` gives for `steps`, which must not load.
fn error(steps: &str, commands: &str) -> String {
    let repo = FixtureRepo::new();
    let text = format!(
        "provider: github\n{commands}workflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
         inputs: ['src/**']\n        steps:\n{steps}"
    );
    repo.write(".cigen/config.yml", &text)
        .write("src/lib.rs", "\n");
    repo.commit("initial");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--format", "json"])
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["valid"], false, "{steps}: {report}");
    report["errors"].to_string()
}

#[test]
fn a_vouch_only_goes_on_a_run_step_with_a_reason() {
    let uses = "          - uses: actions/checkout@v4\n            vouch: fine\n";
    assert!(error(uses, "").contains("`uses: actions/checkout@v4` step"));
    let call = "          - setup: {}\n            vouch: fine\n";
    let commands = "commands:\n  setup:\n    steps:\n      - run: echo hi\n";
    assert!(error(call, commands).contains("calls `setup`"));
    let modules = "          - modules: all\n            vouch: fine\n";
    assert!(error(modules, "").contains("`- modules:` step"));
    for reason in ["\"\"", "\"  \"", "", "3"] {
        let empty = format!("          - run: make\n            vouch: {reason}\n");
        assert!(
            error(&empty, "").contains("isn't a reason in text"),
            "{reason}"
        );
    }
    let inside = "          - run:\n              command: make\n              vouch: fine\n";
    assert!(error(inside, "").contains("inside `run:`"));
}
