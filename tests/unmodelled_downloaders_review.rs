//! #667's first review and its follow-up, end to end: each false skip they proved, run twice on
//! the same commit with what the server holds changed between, must run the job's tests both
//! times.
//!
//! Each downloader is a stand-in on the runner (`provide_command`) that copies the served file
//! where the real one would write it.

mod support;

use support::fixture_repo::FixtureRepo;
use support::skip::{TEST_STEP, WORKFLOW, push, simulator};

/// A repository whose `test` job runs `setup` and then `test`, generated.
fn repo_with(setup: &str, test: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    skip: in_job\n    jobs:\n      \
             test:\n        image: rust:latest\n        inputs: ['src/**', 'ci/**']\n        \
             steps:\n          - run: {{ name: Set up, command: '{setup}' }}\n          \
             - run: {{ name: Run tests, command: '{test}' }}\n"
        ),
    )
    .write("ci/gen.sh", "echo committed\n")
    .write("src/lib.rs", "pub fn one() {}\n")
    .generate_set_aside();
    repo
}

/// Whether the job's tests ran on each of two runs of the same commit, with the file the
/// stand-in `program` copies to `written` changed between them.
fn runs_twice(setup: &str, test: &str, program: &str, written: &str) -> (bool, bool, String) {
    let served = tempfile::tempdir().unwrap();
    let file = served.path().join("gen.sh");
    std::fs::write(&file, "echo one\n").unwrap();
    let repo = repo_with(setup, test);
    let mut sim = simulator(&repo);
    let script = format!("cp '{}' \"{written}\"\n", file.display());
    sim.provide_command(program, &script).unwrap();
    let sha = repo.commit("initial");
    let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
    std::fs::write(&file, "echo two\n").unwrap();
    let second = sim.run(WORKFLOW, &push(&sha)).unwrap();
    (
        first.job("test").ran(TEST_STEP),
        second.job("test").ran(TEST_STEP),
        format!("{first}\n{second}"),
    )
}

fn assert_runs_again(cases: &[(&str, &str, &str, &str)]) {
    for (setup, test, program, written) in cases {
        let (first, second, runs) = runs_twice(setup, test, program, written);
        assert!(first, "{setup}: the first run must run the tests\n{runs}");
        assert!(
            second,
            "{setup}: what it downloads changed, so the job must run again\n{runs}"
        );
    }
}

#[test]
fn a_cloud_copy_with_a_flag_or_another_scheme_runs_again() {
    // MUSTs 1 and 2: `-p` takes no value, and gsutil and gcloud read `s3://` too.
    assert_runs_again(&[
        (
            "gsutil cp -p gs://b/gen.sh ci/gen.sh",
            "sh ci/gen.sh",
            "gsutil",
            "ci/gen.sh",
        ),
        (
            "gsutil cp s3://b/gen.sh ci/gen.sh",
            "sh ci/gen.sh",
            "gsutil",
            "ci/gen.sh",
        ),
        (
            "gcloud storage cp s3://b/gen.sh ci/gen.sh",
            "sh ci/gen.sh",
            "gcloud",
            "ci/gen.sh",
        ),
    ]);
}

#[test]
fn httpie_and_xh_output_into_the_project_runs_again() {
    // MUST 3.
    assert_runs_again(&[
        (
            "http -o ci/gen.sh https://example.com/gen.sh",
            "sh ci/gen.sh",
            "http",
            "ci/gen.sh",
        ),
        (
            "xh --output ci/gen.sh https://example.com/gen.sh",
            "sh ci/gen.sh",
            "xh",
            "ci/gen.sh",
        ),
        (
            "https -o ci/gen.sh example.com/gen.sh",
            "sh ci/gen.sh",
            "https",
            "ci/gen.sh",
        ),
    ]);
}

#[test]
fn an_unlisted_download_in_any_spelling_runs_again() {
    // MUST 4: clustered and attached options, options between, and long output names.
    assert_runs_again(&[
        (
            "fetchtool -qO ci/gen.sh https://example.com/gen.sh",
            "sh ci/gen.sh",
            "fetchtool",
            "ci/gen.sh",
        ),
        (
            "fetchtool -Oci/gen.sh https://example.com/gen.sh",
            "sh ci/gen.sh",
            "fetchtool",
            "ci/gen.sh",
        ),
        (
            "fetchtool -v https://example.com/gen.sh ci/gen.sh",
            "sh ci/gen.sh",
            "fetchtool",
            "ci/gen.sh",
        ),
        (
            "fetchtool https://example.com/gen.sh -v ci/gen.sh",
            "sh ci/gen.sh",
            "fetchtool",
            "ci/gen.sh",
        ),
        (
            "fetchtool --save-to=ci/gen.sh https://example.com/gen.sh",
            "sh ci/gen.sh",
            "fetchtool",
            "ci/gen.sh",
        ),
        (
            "fetchtool --out-file ci/gen.sh https://example.com/gen.sh",
            "sh ci/gen.sh",
            "fetchtool",
            "ci/gen.sh",
        ),
        (
            "npx degit --force https://github.com/o/r ci",
            "sh ci/gen.sh",
            "npx",
            "ci/gen.sh",
        ),
        // The SHOULD: wget2 without an output option writes the URL's file name.
        (
            "wget2 https://example.com/gen.sh",
            "sh gen.sh",
            "wget2",
            "gen.sh",
        ),
    ]);
}

#[test]
fn an_unmodelled_subcommand_of_a_modelled_program_runs_again() {
    // MUST 5.
    assert_runs_again(&[(
        "az storage copy -s https://example.com/gen.sh -d ci/gen.sh",
        "sh ci/gen.sh",
        "az",
        "ci/gen.sh",
    )]);
}

#[test]
fn az_attached_short_values_run_again() {
    // MUST 6: inside the project, then run, and outside it, then read.
    assert_runs_again(&[
        (
            "az storage blob download -c c -n x -fci/gen.sh",
            "sh ci/gen.sh",
            "az",
            "ci/gen.sh",
        ),
        (
            "az storage blob download -c c -n x -f/opt/gen.sh",
            "cat ~/gen.sh",
            "az",
            "$HOME/gen.sh",
        ),
    ]);
}

#[test]
fn a_file_url_destination_runs_again() {
    // #667's follow-up: `file://ci/gen.sh` is the local path `ci/gen.sh`, not a remote.
    assert_runs_again(&[
        (
            "gsutil cp gs://b/gen.sh file://ci/gen.sh",
            "sh ci/gen.sh",
            "gsutil",
            "ci/gen.sh",
        ),
        (
            "gcloud storage cp gs://b/gen.sh file://ci/gen.sh",
            "sh ci/gen.sh",
            "gcloud",
            "ci/gen.sh",
        ),
    ]);
}

#[test]
fn a_cloud_copy_out_of_the_project_runs_again() {
    // #667's follow-up: a destination that climbs out of the project, by #602's rule for `cp`.
    assert_runs_again(&[
        (
            "aws s3 cp s3://b/gen.sh $GITHUB_WORKSPACE/../gen.sh",
            "cat ../gen.sh",
            "aws",
            "$GITHUB_WORKSPACE/../gen.sh",
        ),
        (
            "gsutil cp gs://b/gen.sh $GITHUB_WORKSPACE/../gen.sh",
            "cat ../gen.sh",
            "gsutil",
            "$GITHUB_WORKSPACE/../gen.sh",
        ),
    ]);
}
