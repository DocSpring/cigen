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
