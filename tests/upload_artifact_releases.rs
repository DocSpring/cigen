//! A job pinning `actions/upload-artifact` to a commit cigen's list of its v4 and later releases
//! doesn't hold (a newer release a Renovate bump brings) reads as an older release, whose uploads
//! may replace another job's artifact, so a job downloading it may always run. `validate` and
//! `generate` say so, naming the commit and what to do; `--strict` doesn't fail on it, since
//! updating cigen fixes it.

mod support;

use serde_json::Value;
use support::fixture_repo::FixtureRepo;

const UNLISTED: &str = "0123456789abcdef0123456789abcdef01234567";
const LISTED: &str = "cf430e030ddbb5b0abf93d22962f4752f3646cd9";

fn repo(commit: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        &format!(
            "provider: github
workflows:
  ci:
    jobs:
      build:
        image: ubuntu-latest
        inputs: ['src/**']
        steps:
          - run: make
          - uses: actions/upload-artifact@{commit}
            with: {{ name: bin, path: out, if-no-files-found: error }}
"
        ),
    )
    .write("src/lib.rs", "lib\n");
    repo.commit("initial");
    repo
}

fn notes(repo: &FixtureRepo) -> (bool, Vec<String>) {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--strict", "--format", "json"])
        .output()
        .unwrap();
    let report: Value =
        serde_json::from_slice(&output.stdout).unwrap_or_else(|_| panic!("{output:?}"));
    let notes = (report["warnings"].as_array().unwrap().iter())
        .filter(|warning| warning["code"] == "upload_artifact_unlisted_release")
        .map(|warning| warning["message"].as_str().unwrap().to_string())
        .collect();
    (output.status.success(), notes)
}

#[test]
fn an_unlisted_commit_gets_a_note_that_strict_allows() {
    let repo = repo(UNLISTED);
    let (valid, notes) = notes(&repo);
    assert!(valid, "{notes:?}");
    assert_eq!(
        notes,
        [format!(
            "job `build` pins actions/upload-artifact to {UNLISTED}, which isn't in cigen's list \
             of its releases (up to v7.0.2 (11 Dec 2026)). cigen reads it as a release before v4, \
             whose uploads may replace another job's artifact, so a job that downloads that \
             artifact may always run. Update cigen, or pin a tag (`@v7`)."
        )]
    );
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["generate"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(
        said.contains(&format!(
            "warning: job `build` pins actions/upload-artifact to {UNLISTED}"
        )),
        "{said}"
    );
}

#[test]
fn a_listed_commit_gets_none() {
    let (valid, notes) = notes(&repo(LISTED));
    assert!(valid, "{notes:?}");
    assert_eq!(notes, Vec::<String>::new());
}
