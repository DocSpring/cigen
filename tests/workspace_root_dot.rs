//! A step value of `.` (CircleCI's `persist_to_workspace: { root: . }` and
//! `attach_workspace: { at: . }`, an action's `path: .`) names the working directory. Read as a
//! shell command it would be `.` (`source`) with no file, which fails and can't change
//! directory, so it must not make the job always run (#352).

mod support;

use support::fixture_repo::FixtureRepo;

/// `generate`'s warnings for a repository holding `cigen.yml` and a source file.
fn warnings(config: &str) -> String {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", config)
        .write("src/lib.rs", "pub fn one() {}\n");
    repo.commit("initial");
    let output = support::cigen()
        .current_dir(repo.path())
        .arg("generate")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn a_circleci_workspace_at_the_working_directory_skips() {
    let stderr = warnings(
        "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      build:\n        \
         image: cimg/base:current\n        inputs: ['src/**']\n        steps:\n          \
         - run: mkdir -p dist && cp src/lib.rs dist/\n          \
         - persist_to_workspace:\n              root: .\n              paths: [dist]\n      \
         test:\n        image: cimg/base:current\n        needs: [build]\n        \
         inputs: ['src/**']\n        steps:\n          - attach_workspace:\n              \
         at: .\n          - run: ls dist\n",
    );
    assert!(!stderr.contains("always runs"), "{stderr}");
}

#[test]
fn an_actions_path_of_dot_skips() {
    let stderr = warnings(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
         image: ubuntu-latest\n        inputs: ['src/**']\n        steps:\n          \
         - name: Upload\n            uses: actions/upload-artifact@v4\n            \
         with:\n              name: tree\n              path: .\n",
    );
    assert!(!stderr.contains("always runs"), "{stderr}");
}
