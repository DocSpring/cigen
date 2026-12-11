//! #579 reversed for uploads that can't replace an artifact: from `actions/upload-artifact` v4
//! on, an artifact's name is unique in its run and a second upload of it fails unless it sets
//! `overwrite: true`. So such an upload by a job the downloader doesn't need can't be the one it
//! takes when the needed job's own upload is certain (v4 or later, no `if:` or
//! `continue-on-error`, `if-no-files-found: error`), unless the downloader's own `if` runs it
//! past a failed need. A local action another job
//! uses is read from the project: a composite action uploads only by its own upload steps.

mod support;

use support::fixture_repo::FixtureRepo;
use support::working_directory::always_runs_warning;

/// Whether `test`, which needs `build` and extracts the archive `build` uploads as `assets`,
/// runs every time: `generate` warns, or `cigen hash` uses its hash once. `other`, which `test`
/// doesn't need, runs `other_steps`; `test` gets `test_extra` keys; `files` are written too.
/// `build`'s upload is certain.
fn always_runs(other_steps: &str, test_extra: &str, files: &[(&str, &str)]) -> bool {
    always_runs_with(CERTAIN, other_steps, test_extra, files)
}

/// `build`'s upload step: certain to make the artifact when `build` passes.
const CERTAIN: &str = "          - uses: actions/upload-artifact@v4\n            with:\n              name: assets\n              \
                       path: dist/artifacts.tar.gz\n              if-no-files-found: error\n";

/// [`always_runs`], with `build_upload` as `build`'s upload step.
fn always_runs_with(
    build_upload: &str,
    other_steps: &str,
    test_extra: &str,
    files: &[(&str, &str)],
) -> bool {
    // Steps after `other`'s first, or its whole config from `steps:` (with keys before it).
    let other = if other_steps.contains("        steps:\n") {
        other_steps.to_string()
    } else {
        format!("        steps:\n          - run: sh other/make.sh\n{other_steps}")
    };
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      build:\n        image: rust:latest\n        \
             inputs: ['build/**']\n        steps:\n          - run: sh build/make.sh\n{build_upload}      other:\n        image: rust:latest\n        \
             inputs: ['other/**']\n{other}      \
             test:\n        image: rust:latest\n        inputs: ['src/**']\n        needs: [build]\n{test_extra}        \
             steps:\n          - uses: actions/download-artifact@v4\n            with:\n              name: assets\n              \
             path: ./\n          - run: tar xzf artifacts.tar.gz\n          - run: sh tools/check.sh\n"
        ),
    )
    .write("tools/check.sh", "echo checking\n")
    .write("build/make.sh", "echo building\n")
    .write("other/make.sh", "echo other\n")
    .write("src/lib.rs", "pub fn one() {}\n");
    for (path, text) in files {
        repo.write(path, text);
    }
    // Under `strict_inputs` a step refused for the download is an error, not a job that always
    // runs. Only `test`'s count: another job's refusal says nothing about it.
    if let Err(error) = repo.try_generate() {
        assert!(support::says_refused(&error), "{error}");
        return (error.lines())
            .any(|line| line.starts_with("error:") && line.contains("job `test`"));
    }
    if always_runs_warning(&repo).is_some() {
        return true;
    }
    repo.commit("initial");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8_lossy(&output.stderr).contains("wrote a file cigen can't name")
}

/// An upload of `assets` by `uses`, with `more` lines under `with:`.
fn upload(uses: &str, more: &str) -> String {
    format!(
        "          - uses: {uses}\n            with:\n              name: assets\n              path: dist\n{more}"
    )
}

/// A composite action whose steps are `steps` (indented as a list under `steps:`).
fn composite(steps: &str) -> String {
    format!("runs:\n  using: composite\n  steps:\n{steps}")
}

const LOCAL: &str = "          - uses: ./.github/actions/up\n";
const ACTION: &str = ".github/actions/up/action.yml";
const RUNS: &str = "    - run: echo logging in\n      shell: bash\n";
const SHA_V7: &str = "actions/upload-artifact@cf430e030ddbb5b0abf93d22962f4752f3646cd9";

/// A composite upload step of `assets` with `uses` and `more` lines under `with:`.
fn composite_upload(uses: &str, more: &str) -> String {
    format!("    - uses: {uses}\n      with:\n        name: assets\n        path: dist\n{more}")
}

#[test]
fn uploads_that_cant_replace_the_artifact_leave_it_skipping() {
    assert!(!always_runs("", "", &[]), "baseline");
    let nested = "    - uses: ./.github/actions/inner\n";
    for (what, steps, files) in [
        (
            "upload-artifact@v4",
            upload("actions/upload-artifact@v4", ""),
            vec![],
        ),
        (
            "upload-artifact@v4.6.2",
            upload("Actions/Upload-Artifact@v4.6.2", ""),
            vec![],
        ),
        ("a release SHA", upload(SHA_V7, ""), vec![]),
        (
            "overwrite: false",
            upload(
                "actions/upload-artifact@v7",
                "              overwrite: false\n",
            ),
            vec![],
        ),
        (
            "a composite action that uploads nothing",
            LOCAL.to_string(),
            vec![(ACTION, composite(RUNS))],
        ),
        (
            "a composite action's v4 upload",
            LOCAL.to_string(),
            vec![(
                ACTION,
                composite(&composite_upload("actions/upload-artifact@v4", "")),
            )],
        ),
        (
            "a composite action in a checkout's `path`",
            "        checkout:\n          path: src\n".to_string()
                + "        steps:\n          - run: echo other\n          - uses: ./src/.github/actions/up\n",
            vec![(ACTION, composite(RUNS))],
        ),
        (
            "a composite action using one that uploads nothing",
            LOCAL.to_string(),
            vec![
                (ACTION, composite(nested)),
                (".github/actions/inner/action.yml", composite(RUNS)),
            ],
        ),
    ] {
        let files: Vec<(&str, &str)> = files.iter().map(|(p, t)| (*p, t.as_str())).collect();
        assert!(
            !always_runs(&steps, "", &files),
            "{what}: the job always runs"
        );
    }
}

#[test]
fn uploads_that_may_replace_the_artifact_make_it_run() {
    let nested = "    - uses: ./.github/actions/inner\n";
    for (what, steps, test_extra, files) in [
        (
            "upload-artifact@v3",
            upload("actions/upload-artifact@v3", ""),
            "",
            vec![],
        ),
        (
            "an unknown SHA",
            upload(
                "actions/upload-artifact@0123456789abcdef0123456789abcdef01234567",
                "",
            ),
            "",
            vec![],
        ),
        (
            "overwrite: true",
            upload(
                "actions/upload-artifact@v4",
                "              overwrite: true\n",
            ),
            "",
            vec![],
        ),
        (
            "overwrite from an expression",
            upload(
                "actions/upload-artifact@v4",
                "              overwrite: ${{ inputs.o }}\n",
            ),
            "",
            vec![],
        ),
        (
            "a downloader that runs past a failed need",
            upload("actions/upload-artifact@v4", ""),
            "        github:\n          if: ${{ !cancelled() }}\n",
            vec![],
        ),
        (
            "a composite action's v3 upload",
            LOCAL.to_string(),
            "",
            vec![(
                ACTION,
                composite(&composite_upload("actions/upload-artifact@v3", "")),
            )],
        ),
        (
            "a composite action's overwriting upload",
            LOCAL.to_string(),
            "",
            vec![(
                ACTION,
                composite(&composite_upload(
                    "actions/upload-artifact@v4",
                    "        overwrite: true\n",
                )),
            )],
        ),
        (
            "a composite action using one with a v3 upload",
            LOCAL.to_string(),
            "",
            vec![
                (ACTION, composite(nested)),
                (
                    ".github/actions/inner/action.yml",
                    composite(&composite_upload("actions/upload-artifact@v3", "")),
                ),
            ],
        ),
        (
            "a JavaScript local action",
            LOCAL.to_string(),
            "",
            vec![(
                ACTION,
                "runs:\n  using: node20\n  main: index.js\n".to_string(),
            )],
        ),
        (
            "a local action with no action file",
            LOCAL.to_string(),
            "",
            vec![],
        ),
    ] {
        let files: Vec<(&str, &str)> = files.iter().map(|(p, t)| (*p, t.as_str())).collect();
        assert!(
            always_runs(&steps, test_extra, &files),
            "{what}: the job can skip"
        );
    }
}

#[test]
fn a_needed_upload_that_may_not_happen_lets_another_jobs_supply_it() {
    let other = upload("actions/upload-artifact@v4", "");
    for (what, build_upload) in [
        (
            "no `if-no-files-found`",
            CERTAIN.replace("              if-no-files-found: error\n", ""),
        ),
        (
            "`if-no-files-found: warn`",
            CERTAIN.replace(": error", ": warn"),
        ),
        (
            "an `if:`",
            CERTAIN.replace(
                "          - uses:",
                "          - if: github.ref == 'refs/heads/main'\n            uses:",
            ),
        ),
        (
            "`continue-on-error`",
            CERTAIN.replace(
                "          - uses:",
                "          - continue-on-error: true\n            uses:",
            ),
        ),
        ("a v3 upload", CERTAIN.replace("@v4", "@v3")),
    ] {
        assert!(
            always_runs_with(&build_upload, &other, "", &[]),
            "{what}: the job can skip"
        );
        // Control: with no other upload of the name, the job still skips.
        assert!(
            !always_runs_with(&build_upload, "", "", &[]),
            "{what}: the job always runs alone"
        );
    }
}
