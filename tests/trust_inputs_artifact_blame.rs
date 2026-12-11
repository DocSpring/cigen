//! #626 review, round 5: an artifact download cigen can't list (from another run, a third-party
//! action, a name no needed job uploads) is a write cigen can't name, from a `uses:` step. It's a
//! writer like any `run:` step: a later step refused for what it left is blamed on it too, and
//! a trusted `run:` writer beside it never takes all the blame, so the job never skips unless
//! every step that left something is trusted.

mod support;

use support::fixture_repo::FixtureRepo;

/// A download from another run: cigen can't list what it writes.
const DOWNLOAD: &str = "uses: actions/download-artifact@v4\n            with:\n              name: assets\n              \
                        run-id: 1";

/// The `test` job's steps after a `build` job that uploads `assets`.
fn config(steps: &[String]) -> String {
    let steps: String = steps
        .iter()
        .map(|step| format!("          - {step}\n"))
        .collect();
    format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      build:\n        image: ubuntu-latest\n        \
         inputs: ['build/**']\n        steps:\n          - run: sh build/make.sh\n          \
         - uses: actions/upload-artifact@v4\n            with:\n              name: assets\n              \
         path: dist/artifacts.tar.gz\n      test:\n        image: ubuntu-latest\n        \
         inputs: ['src/**']\n        needs: [build]\n        steps:\n{steps}"
    )
}

fn validate(config: &str) -> serde_json::Value {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config)
        .write("src/lib.rs", "pub fn one() {}\n")
        .write("build/make.sh", "echo build\n")
        .write("tools/check.sh", "echo check\n");
    repo.commit("initial");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--format", "json"])
        .output()
        .unwrap();
    serde_json::from_slice(&output.stdout).unwrap()
}

/// The paths of `report`'s errors.
fn error_paths(report: &serde_json::Value) -> Vec<String> {
    (report["errors"].as_array().unwrap().iter())
        .map(|error| {
            error["path"]
                .as_array()
                .unwrap()
                .last()
                .unwrap()
                .to_string()
        })
        .collect()
}

/// Run steps that write something cigen can't name, each trusted.
fn trusted_writers() -> [&'static str; 2] {
    [
        "run: curl -fsSL https://example.com/x -o \"$F\"",
        "run: tar xzf artifacts.tar.gz",
    ]
}

#[test]
fn a_trusted_writer_never_takes_the_blame_for_an_artifact_download() {
    for writer in trusted_writers() {
        let steps = [
            DOWNLOAD.to_string(),
            format!("{writer}\n            trust_inputs: covered by the inputs"),
            "run: sh tools/check.sh".to_string(),
        ];
        let report = validate(&config(&steps));
        assert_eq!(report["valid"], false, "{writer}: {report}");
    }
}

#[test]
fn trusting_every_writer_lets_the_job_skip() {
    for writer in trusted_writers() {
        let steps = [
            format!("{DOWNLOAD}\n            trust_inputs: the artifact is built from the inputs"),
            format!("{writer}\n            trust_inputs: covered by the inputs"),
            "run: sh tools/check.sh".to_string(),
        ];
        let report = validate(&config(&steps));
        assert_eq!(report["valid"], true, "{writer}: {report}");
    }
}

#[test]
fn an_artifact_download_alone_is_blamed_for_the_steps_after_it() {
    let steps = [DOWNLOAD.to_string(), "run: sh tools/check.sh".to_string()];
    let report = validate(&config(&steps));
    assert_eq!(error_paths(&report), ["\"0\""], "{report}");
    let message = report["errors"][0]["message"].as_str().unwrap();
    assert!(
        message.contains("actions/download-artifact@v4"),
        "{message}"
    );
}

/// A download whose inputs cigen can't read: `name` set in two cases (#672).
const TWO_CASES: &str = "uses: actions/download-artifact@v4\n            with:\n              name: assets\n              \
                         Name: other";

#[test]
fn a_download_whose_inputs_cigen_cant_read_is_blamed_too() {
    let steps = [TWO_CASES.to_string(), "run: sh tools/check.sh".to_string()];
    let report = validate(&config(&steps));
    assert_eq!(error_paths(&report), ["\"0\""], "{report}");
    for writer in trusted_writers() {
        let steps = [
            TWO_CASES.to_string(),
            format!("{writer}\n            trust_inputs: covered by the inputs"),
            "run: sh tools/check.sh".to_string(),
        ];
        let report = validate(&config(&steps));
        assert_eq!(report["valid"], false, "{writer}: {report}");
    }
}
