//! The checks on commit flags (`flags:`) and `run_if_flag`: each problem is an `invalid_flag`
//! error that says what to change.

mod support;

use support::fixture_repo::FixtureRepo;

fn error(config: &str) -> String {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config);
    repo.try_generate().unwrap_err()
}

const JOBS: &str = "workflows:\n  ci:\n    jobs:\n      build:\n        image: cimg/base:current\n        \
                    run_if_flag: extra\n        steps: [{ run: make }]\n      test:\n        \
                    image: cimg/base:current\n        needs: [build]\n        steps: [{ run: make test }]\n";

#[test]
fn a_job_that_needs_a_gated_job_must_wait_for_its_flags() {
    let error = error(&format!(
        "provider: circleci\nflags:\n  extra: {{ subject: '[extra]' }}\n{JOBS}"
    ));
    assert!(
        error.contains("job `test` needs `build`, which runs only with flag extra"),
        "{error}"
    );
}

#[test]
fn run_if_flag_names_a_defined_flag() {
    let error = error(
        "provider: circleci\nflags:\n  other: { subject: '[other]' }\nworkflows:\n  ci:\n    jobs:\n      \
         build:\n        image: cimg/base:current\n        run_if_flag: extra\n        steps: [{ run: make }]\n",
    );
    assert!(
        error.contains("waits for flag `extra`, which `flags` doesn't define"),
        "{error}"
    );
    assert!(error.contains("Flags: other."), "{error}");
}

#[test]
fn a_flag_needs_a_subject_and_a_good_name() {
    let error = error(
        "provider: circleci\nflags:\n  Bad-Name: { subject: '[x]' }\n  empty: { subject: ' ' }\n\
         workflows:\n  ci:\n    jobs:\n      build:\n        image: cimg/base:current\n        steps: [{ run: make }]\n",
    );
    assert!(error.contains("`Bad-Name` can't name a flag"), "{error}");
    assert!(error.contains("flag `empty` needs a `subject`"), "{error}");
}

/// A flag can't make a job skip: there's no key for it, and an unknown key is an error.
#[test]
fn a_flag_has_no_way_to_skip() {
    let error = error(
        "provider: circleci\nflags:\n  quick: { subject: '[quick]', effect: skip }\n\
         workflows:\n  ci:\n    jobs:\n      build:\n        image: cimg/base:current\n        steps: [{ run: make }]\n",
    );
    assert!(
        error.contains("unknown variant `skip`, expected `rerun`"),
        "{error}"
    );
}

#[test]
fn github_actions_doesnt_read_flags_yet() {
    let error = error(
        "provider: github\nflags:\n  extra: { subject: '[extra]' }\n\
         workflows:\n  ci:\n    jobs:\n      build:\n        image: rust:latest\n        steps: [{ run: make }]\n",
    );
    assert!(
        error.contains("GitHub Actions doesn't read commit flags yet"),
        "{error}"
    );
}

#[test]
fn after_may_name_a_gated_job() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: circleci\nflags:\n  extra: {{ subject: '[extra]' }}\n{}",
            JOBS.replace("needs: [build]", "after: [build]")
        ),
    );
    repo.try_generate().unwrap();
}

/// Every problem in a flag's own settings is an `invalid_flag` error at its path, serde's too.
#[test]
fn a_flag_setting_error_is_invalid_flag_at_its_path() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: circleci\nflags:\n  quick: { subject: '[quick]', effect: skip }\n  other: { subjct: x }\n\
         workflows:\n  ci:\n    jobs:\n      build:\n        image: cimg/base:current\n        steps: [{ run: make }]\n",
    );
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--config", ".cigen", "--format", "json"])
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let errors = report["errors"].as_array().unwrap();
    let mut found: Vec<(String, String)> = errors
        .iter()
        .map(|error| {
            let code = error["code"].as_str().unwrap().to_string();
            let path: Vec<&str> = error["path"]
                .as_array()
                .unwrap()
                .iter()
                .map(|key| key.as_str().unwrap())
                .collect();
            let path = path.join(".");
            (code, path)
        })
        .collect();
    found.sort();
    assert_eq!(
        found,
        [
            ("invalid_flag".to_string(), "flags.other".to_string()),
            ("invalid_flag".to_string(), "flags.other.subjct".to_string()),
            ("invalid_flag".to_string(), "flags.quick.effect".to_string()),
        ],
        "{report}"
    );
}

#[test]
fn two_flags_cant_share_a_subject() {
    let error = error(
        "provider: circleci\nflags:\n  a: { subject: '[x]' }\n  b: { subject: '[x]' }\n\
         workflows:\n  ci:\n    jobs:\n      build:\n        image: cimg/base:current\n        steps: [{ run: make }]\n",
    );
    assert!(
        error.contains("flags `a` and `b` have the same `subject`"),
        "{error}"
    );
}

#[test]
fn a_subject_inside_another_is_a_warning() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: circleci\nflags:\n  all: { subject: '[run all]' }\n  run: { subject: 'run' }\n\
         workflows:\n  ci:\n    jobs:\n      build:\n        image: cimg/base:current\n        steps: [{ run: make }]\n",
    );
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["generate", "--config", ".cigen", "--format", "json"])
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let warnings = report["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 1, "{report}");
    assert_eq!(warnings[0]["code"], "flag_subject_overlap");
    let message = warnings[0]["message"].as_str().unwrap();
    assert!(
        message.contains("flag `all`'s subject `[run all]` contains flag `run`'s (`run`)"),
        "{message}"
    );
}

#[test]
fn run_if_flag_cant_be_an_empty_list() {
    let error = error(
        "provider: circleci\nflags:\n  extra: { subject: '[extra]' }\nworkflows:\n  ci:\n    jobs:\n      \
         build:\n        image: cimg/base:current\n        run_if_flag: []\n        steps: [{ run: make }]\n",
    );
    assert!(
        error.contains("job `build` has `run_if_flag: []`, which names no flag"),
        "{error}"
    );
}

/// With a gated job, generation writes `.circleci/ungated.yml` without it; without one, the file
/// goes, like any file cigen stops generating.
#[test]
fn ungated_yml_comes_and_goes_with_the_gated_jobs() {
    let repo = FixtureRepo::new();
    let config = format!("provider: circleci\nflags:\n  extra: {{ subject: '[extra]' }}\n{JOBS}")
        .replace("needs: [build]", "after: [build]");
    repo.write(".cigen/config.yml", &config).generate();
    let ungated = repo.path().join(".circleci/ungated.yml");
    let text = std::fs::read_to_string(&ungated).unwrap();
    let parsed: serde_yaml::Value = serde_yaml::from_str(&text).unwrap();
    assert!(parsed["jobs"].get("test").is_some(), "{text}");
    assert!(parsed["jobs"].get("build").is_none(), "{text}");

    repo.write(
        ".cigen/config.yml",
        &config.replace("run_if_flag: extra\n        ", ""),
    )
    .generate();
    assert!(!ungated.exists());
}
