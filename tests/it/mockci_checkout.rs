//! mockci's `actions/checkout` sparse options, as the action reads them: `sparse-checkout` lists
//! the patterns, and `sparse-checkout-cone-mode` only says how to read them, so on its own it
//! checks out everything.

use crate::support;

use cigen_mockci::{Event, Outcome, Simulator};
use support::fixture_repo::FixtureRepo;

const WORKFLOW: &str = ".github/workflows/ci.yml";

/// Runs a job that checks out with `with` (YAML flow mapping), then lists what it got.
fn checked_out(with: &str) -> String {
    let repo = FixtureRepo::new();
    repo.write(
        WORKFLOW,
        &format!(
            "on: push\njobs:\n  job:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4\n        \
             with: {with}\n      - name: list\n        run: ls src docs 2>&1 || true\n"
        ),
    )
    .write("src/app.txt", "app\n")
    .write("docs/guide.txt", "guide\n");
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
    assert_eq!(run.job("job").result, Outcome::Success, "{run}");
    run.job("job").step("list").log.clone()
}

#[test]
fn cone_mode_alone_checks_out_everything() {
    let log = checked_out("{ sparse-checkout-cone-mode: false }");
    assert!(log.contains("app.txt"), "{log}");
    assert!(log.contains("guide.txt"), "{log}");
}

#[test]
fn sparse_checkout_leaves_out_what_its_patterns_dont_name() {
    let log = checked_out("{ sparse-checkout: src, sparse-checkout-cone-mode: false }");
    assert!(log.contains("app.txt"), "{log}");
    assert!(!log.contains("guide.txt"), "{log}");
}
