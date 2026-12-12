//! A job's `artifacts:` (sc-9471's config, restored by nothing yet): validate refuses what can't
//! be kept with the job's pass, and each refusal names the fix.

mod support;

use serde_json::Value as Json;
use support::fixture_repo::FixtureRepo;

/// `build` (with `build_extra` under it) and `test`, which needs it, under `skip: planner`.
fn config(top: &str, build_extra: &str) -> String {
    format!(
        "provider: github\n{top}workflows:\n  ci:\n    skip: planner\n    jobs:\n      \
         build:\n        inputs: ['src/**']\n{build_extra}        steps:\n          - run: make\n      \
         test:\n        needs: [build]\n        inputs: ['tests/**']\n        steps:\n          - run: make test\n"
    )
}

/// Validates `config` and returns its `invalid_artifacts` errors.
fn refusals(config: &str) -> Vec<Json> {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", config);
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--format", "json"])
        .output()
        .unwrap();
    let report: Json = serde_json::from_slice(&output.stdout).unwrap();
    report["errors"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|error| error["code"] == "invalid_artifacts")
        .collect()
}

fn path(error: &Json) -> Vec<&str> {
    error["path"]
        .as_array()
        .unwrap()
        .iter()
        .map(|part| part.as_str().unwrap())
        .collect()
}

fn says(error: &Json, key: &str, text: &str) {
    assert!(
        error[key].as_str().unwrap().contains(text),
        "{key} lacks {text:?}: {error}"
    );
}

#[test]
fn plain_artifacts_validate() {
    let config = config("", "        artifacts: [{path: dist}]\n");
    assert!(refusals(&config).is_empty());
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &config);
    repo.try_generate().unwrap();
}

#[test]
fn retention_is_refused() {
    let errors = refusals(&config(
        "",
        "        artifacts:\n          - path: dist\n          - path: out\n            retention: 30d\n",
    ));
    assert_eq!(errors.len(), 1, "{errors:?}");
    let error = &errors[0];
    assert_eq!(
        path(error),
        [
            "workflows",
            "ci",
            "jobs",
            "build",
            "artifacts",
            "1",
            "retention"
        ]
    );
    says(error, "message", "job `build` gives `out` a `retention`");
    says(error, "message", "expire with it");
    says(error, "suggestion", "Remove `retention`");
}

#[test]
fn a_pass_store_is_refused() {
    let store = "pass_store:\n  url: https://store.example/cigen\n";
    let errors = refusals(&config(store, "        artifacts: [{path: dist}]\n"));
    assert_eq!(errors.len(), 1, "{errors:?}");
    let error = &errors[0];
    assert_eq!(
        path(error),
        ["workflows", "ci", "jobs", "build", "artifacts"]
    );
    says(
        error,
        "message",
        "`pass_store` keeps its passes apart from them",
    );
    says(error, "suggestion", "Remove `pass_store`");
    says(error, "suggestion", "or remove `artifacts:` from `build`");
    // Without `artifacts:`, the same store is fine.
    assert!(refusals(&config(store, "")).is_empty());
}

#[test]
fn a_matrix_job_is_refused() {
    for extra in [
        "        matrix:\n          arch: [amd64, arm64]\n",
        "        github:\n          strategy:\n            matrix:\n              arch: [amd64, arm64]\n",
    ] {
        let errors = refusals(&config(
            "",
            &format!("{extra}        artifacts: [{{path: dist}}]\n"),
        ));
        assert_eq!(errors.len(), 1, "{extra}: {errors:?}");
        let error = &errors[0];
        assert_eq!(
            path(error),
            ["workflows", "ci", "jobs", "build", "artifacts"]
        );
        says(error, "message", "job `build` is a matrix job");
        says(error, "suggestion", "Remove `artifacts:` from `build`");
        assert!(refusals(&config("", extra)).is_empty(), "{extra}");
    }
}

#[test]
fn an_output_outside_the_checkout_is_refused() {
    for (output, problem) in [
        ("~/x", "is under the home directory"),
        ("/abs", "is absolute"),
        ("a/../..", "has a `..` part"),
        ("", "is empty"),
        (".", "has a `.` or empty part"),
        ("./dist", "has a `.` or empty part"),
        ("dist//x", "has a `.` or empty part"),
        ("*", "is a glob"),
        ("dist/*.js", "is a glob"),
        (".git", "is in `.git`"),
        (":/dist", "starts with `:`"),
        (":(glob)dist", "starts with `:`"),
        ("sub/.GIT/hooks", "is in `.git`"),
    ] {
        let errors = refusals(&config(
            "",
            &format!("        artifacts: [{{path: '{output}'}}]\n"),
        ));
        assert_eq!(errors.len(), 1, "{output}: {errors:?}");
        let error = &errors[0];
        assert_eq!(
            path(error),
            ["workflows", "ci", "jobs", "build", "artifacts", "0", "path"]
        );
        says(
            error,
            "message",
            &format!("job `build`'s artifact `{output}` {problem}"),
        );
        says(error, "suggestion", "relative to the checkout's root");
    }
    // A plain path, a trailing `/` and a hidden directory other than `.git` are fine.
    for output in ["dist", "dist/", "target/release/app", ".next"] {
        let errors = refusals(&config(
            "",
            &format!("        artifacts: [{{path: '{output}'}}]\n"),
        ));
        assert!(errors.is_empty(), "{output}: {errors:?}");
    }
}

#[test]
fn an_upload_named_like_cigens_outputs_is_refused() {
    let upload = |name: &str| {
        config(
            "",
            "",
        )
        .replace(
            "          - run: make test\n",
            &format!(
                "          - run: make test\n          - uses: actions/upload-artifact@v4\n            with: {{ name: {name}, path: out }}\n"
            ),
        )
    };
    let errors = refusals(&upload("cigen-outputs-build"));
    assert_eq!(errors.len(), 1, "{errors:?}");
    let error = &errors[0];
    assert_eq!(
        path(error),
        [
            "workflows",
            "ci",
            "jobs",
            "test",
            "steps",
            "1",
            "with",
            "name"
        ]
    );
    says(
        error,
        "message",
        "uploads an artifact named `cigen-outputs-build`",
    );
    says(error, "suggestion", "doesn't start with `cigen-outputs-`");
    assert!(refusals(&upload("reports")).is_empty());

    // A merge group's gate uploads `cigen-passes-<attempt>`, for the default branch.
    let errors = refusals(&upload("cigen-passes-1"));
    assert_eq!(errors.len(), 1, "{errors:?}");
    says(
        &errors[0],
        "message",
        "uploads an artifact named `cigen-passes-1`, a name cigen reserves for the passes a merge group's gate hands the default branch",
    );
    says(
        &errors[0],
        "suggestion",
        "doesn't start with `cigen-passes-`",
    );
    assert!(refusals(&upload("cigen-passed")).is_empty());
}

/// Two producers of `dist` for one job: the second unpack would replace the first's files.
#[test]
fn overlapping_outputs_of_one_jobs_producers_are_refused() {
    let config = "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      \
         web:\n        inputs: ['web/**']\n        artifacts: [{path: dist}]\n        steps:\n          - run: make web\n      \
         api:\n        inputs: ['api/**']\n        artifacts: [{path: dist/api}]\n        steps:\n          - run: make api\n      \
         test:\n        needs: [web, api]\n        inputs: ['tests/**']\n        steps:\n          - run: make test\n";
    let errors = refusals(config);
    assert_eq!(errors.len(), 1, "{errors:?}");
    let error = &errors[0];
    assert_eq!(path(error), ["workflows", "ci", "jobs", "test", "needs"]);
    says(error, "message", "`dist` and `dist/api` overlap");
    says(error, "suggestion", "separate directories");
    let apart = config.replace("path: dist}", "path: dist/web}");
    assert!(refusals(&apart).is_empty());
}
