//! On CircleCI, an `after` job with an approval upstream of it that the dependent doesn't need
//! itself is refused by `cigen generate` and `cigen validate` (`after_approval`), so CircleCI's
//! continue plan, which reads the generated config, never meets one; `cigen plan` plans only
//! GitHub workflows, which have no approval jobs. When the dependent runs and the `after` job
//! skips, the plan would leave the approval out too, and the dependent would run unapproved (the
//! #226 r2 review's probe). The check itself is tested in `src/orchestrator/after_checks/tests.rs`.

mod support;

use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      hold:\n        \
    circleci: { type: approval }\n      smoke:\n        image: cimg/base:current\n        \
    needs: [hold]\n        steps: [{ run: ./smoke }]\n      migrate:\n        \
    image: cimg/base:current\n        needs: [hold]\n        inputs: ['db/**']\n        steps: [{ run: ./migrate }]\n      \
    deploy:\n        image: cimg/base:current\n        after: [migrate]\n        \
    steps: [{ run: ./deploy }]\n";

fn run(config: &str, args: &[&str]) -> (bool, String) {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", config)
        .write("smoke", "echo smoke\n")
        .write("migrate", "echo migrate\n")
        .write("deploy", "echo deploy\n");
    repo.commit("initial");
    let output = support::cigen()
        .args(args)
        .current_dir(repo.path())
        .output()
        .unwrap();
    (
        output.status.success(),
        format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ),
    )
}

#[test]
fn generate_and_validate_refuse_an_approval_upstream_of_an_after_job() {
    for args in [&["generate"][..], &["validate"][..]] {
        let (ok, out) = run(CONFIG, args);
        assert!(!ok, "{args:?} succeeded: {out}");
        assert!(
            out.contains(
                "job `deploy` has `migrate` in its `after`, but `hold`, upstream of `migrate`, is an approval"
            ),
            "{args:?}: {out}"
        );
    }
    let (_, out) = run(CONFIG, &["validate", "--format", "json"]);
    assert!(out.contains("\"after_approval\""), "{out}");
}

#[test]
fn needing_the_approval_itself_is_accepted() {
    let config = CONFIG.replace(
        "after: [migrate]",
        "needs: [hold]\n        after: [migrate]",
    );
    let (ok, out) = run(&config, &["validate"]);
    assert!(ok, "{out}");
}

/// A `migrate` with no inputs never skips on a pass, so the plan never leaves `hold` out while
/// `deploy` runs: when `migrate` runs, `deploy` waits for it and so for `hold` (#839).
#[test]
fn an_after_job_that_never_skips_may_have_an_approval_upstream() {
    let config = CONFIG.replace("        inputs: ['db/**']\n", "");
    for args in [&["generate"][..], &["validate"][..]] {
        let (ok, out) = run(&config, args);
        assert!(ok, "{args:?} failed: {out}");
    }
}
