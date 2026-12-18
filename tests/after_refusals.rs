//! Every command that reads the generated graph refuses an `after` edge the dependent consumes
//! across: `cigen generate`, `cigen plan` and `cigen validate` (`after_consumed`). The checks
//! themselves are tested one by one in `src/orchestrator/after_checks/tests.rs`.

mod support;

use support::fixture_repo::FixtureRepo;

const CONSUMED: &str = "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      \
    build:\n        inputs: ['src/**']\n        steps:\n          - run: ./build\n      \
    test:\n        after: [build]\n        inputs: ['tests/**']\n        env:\n          \
    VERSION: ${{ needs.build.outputs.version }}\n        steps:\n          - run: ./test\n";

const MESSAGE: &str = "job `test` has `build` in its `after`, but reads `needs.build` from it";

fn repo(config: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", config)
        .write("src/build", "b\n")
        .write("tests/test", "t\n")
        .write("build", "echo build\n")
        .write("test", "echo test\n");
    repo.commit("initial");
    repo
}

fn refuses(repo: &FixtureRepo, args: &[&str]) -> String {
    let output = support::cigen()
        .args(args)
        .current_dir(repo.path())
        .output()
        .unwrap();
    assert!(!output.status.success(), "{args:?} succeeded");
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn generate_plan_and_validate_refuse_a_consumed_after_edge() {
    let repo = repo(CONSUMED);
    for args in [&["generate"][..], &["plan"][..], &["validate"][..]] {
        let out = refuses(&repo, args);
        assert!(out.contains(MESSAGE), "{args:?}: {out}");
        assert!(
            out.contains("Move `build` from `after` to `needs`"),
            "{args:?}: {out}"
        );
    }
    let out = refuses(&repo, &["validate", "--format", "json"]);
    assert!(out.contains("\"after_consumed\""), "{out}");
}

/// On CircleCI too, where no GitHub plan is read: a workspace persisted by the `after` job.
#[test]
fn generate_and_validate_refuse_it_on_circleci() {
    let repo = repo(
        "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      build:\n        \
         image: cimg/base:current\n        inputs: ['src/**']\n        steps:\n          \
         - persist_to_workspace: { root: ., paths: [dist] }\n      test:\n        \
         image: cimg/base:current\n        after: [build]\n        inputs: ['tests/**']\n        \
         steps:\n          - attach_workspace: { at: . }\n",
    );
    for args in [&["generate"][..], &["validate"][..]] {
        let out = refuses(&repo, args);
        assert!(
            out.contains("job `test` has `build` in its `after`, but attaches the workspace, which `build` persists to"),
            "{args:?}: {out}"
        );
    }
}

#[test]
fn the_same_edge_as_a_need_is_accepted() {
    let repo = repo(&CONSUMED.replace("after: [build]", "needs: [build]"));
    let output = support::cigen()
        .args(["validate"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
}
