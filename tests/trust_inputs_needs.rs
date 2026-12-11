//! A job that runs every time anyway (`always_run`, no `inputs`) gets no error for a step cigen
//! refuses. A job that needs one runs every time too, and `generate`, `validate` and `cigen plan`
//! name that need, the step and where it is, rather than only "a job it needs" (#614).

mod support;

use support::fixture_repo::FixtureRepo;
use support::plan_reasons::reason_of;

/// The step and location each message names.
const NAMED: [&str; 3] = [
    "`build`",
    "step 0 `Link gems`",
    "workflows.ci.jobs.build.steps.0",
];

/// `build` sets `always_run` and links gems at names cigen can't see; `test` needs it.
fn repo() -> FixtureRepo {
    repo_with("        always_run: true\n        inputs: ['src/**']\n")
}

/// The same, with `build`'s `always_run` and `inputs` lines replaced by `build_keys`.
fn repo_with(build_keys: &str) -> FixtureRepo {
    let config = "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      build:\n        \
                  image: ubuntu-latest\n{build_keys}        steps:\n          \
                  - name: Link gems\n            run: for dir in /opt/app/plugins/*/gems; do ln -s \"$dir\" \
                  \"plugins/$(basename \"$dir\")\"; done\n      test:\n        image: ubuntu-latest\n        \
                  needs: [build]\n        inputs: ['src/**']\n        steps:\n          - run: cargo test\n";
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &config.replace("{build_keys}", build_keys),
    )
    .write("src/lib.rs", "pub fn one() {}\n");
    repo.commit("initial");
    repo
}

fn names_the_need(text: &str) {
    for part in NAMED {
        assert!(text.contains(part), "{part}: {text}");
    }
    assert!(text.contains("a job it needs"), "{text}");
}

#[test]
fn generate_names_the_need_and_its_step() {
    let repo = repo();
    let output = support::cigen()
        .current_dir(repo.path())
        .arg("generate")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    let note = (stderr.lines())
        .find(|line| {
            line.contains("job test runs every time") || line.contains("job `test` runs every time")
        })
        .unwrap_or_else(|| panic!("no note for `test`: {stderr}"));
    names_the_need(note);
}

#[test]
fn validate_names_the_need_once() {
    let repo = repo();
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--format", "json"])
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["valid"], true, "{report}");
    let never_skips: Vec<&str> = (report["warnings"].as_array().unwrap().iter())
        .filter(|warning| warning["code"] == "job_never_skips")
        .map(|warning| warning["message"].as_str().unwrap())
        .collect();
    // `build` sets `always_run`, so only `test` is warned, once.
    assert_eq!(never_skips.len(), 1, "{never_skips:#?}");
    assert!(never_skips[0].contains("`test`"), "{never_skips:#?}");
    names_the_need(never_skips[0]);
}

#[test]
fn the_plan_names_the_need_and_its_step() {
    let repo = repo();
    let (verdict, reason) = reason_of(&repo, "test");
    assert_ne!(verdict, "skips", "{reason}");
    for part in [
        "`build`",
        "step 0 `Link gems`",
        "workflows.ci.jobs.build.steps.0",
    ] {
        assert!(reason.contains(part), "{part}: {reason}");
    }
}

#[test]
fn a_job_that_runs_every_time_anyway_gets_no_error() {
    for build_keys in ["        always_run: true\n        inputs: ['src/**']\n", ""] {
        let repo = repo_with(build_keys);
        let output = support::cigen()
            .current_dir(repo.path())
            .arg("generate")
            .output()
            .unwrap();
        assert!(output.status.success(), "{build_keys}: {output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("job `build`"), "{stderr}");
        // `always_run` names the step it would refuse; no `inputs` is reason enough on its own.
        assert_eq!(
            stderr.contains("Link gems"),
            !build_keys.is_empty(),
            "{stderr}"
        );
    }
}
