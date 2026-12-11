//! #634, end to end: copies from cloud storage, and downloads by programs cigen doesn't model.
//! A copy from a bucket into the project is a write a later step may run; one outside it, or a
//! download by a program cigen doesn't model, makes the job always run. When what the server
//! holds changes and nothing in the commit does, the job runs again; an upload skips the second
//! time.
//!
//! The downloaders are stand-ins on the runner (`provide_command`): each copies the served file to
//! its last argument, as the real one would copy what the bucket or server holds.

mod support;

use std::path::Path;

use support::fixture_repo::FixtureRepo;
use support::skip::{TEST_STEP, WORKFLOW, push, simulator};
use support::working_directory::{always_runs_warning, fixture};

const UNNAMED: &str = "an earlier step wrote a file cigen can't name";
/// A copy to a named file is carried, so the step that runs it is refused for that.
const RUNS_WRITTEN: &str = "a file the step wrote, run or read by a command that may run it";

/// The job's warning, for a step running `first` and then one running `second`.
fn two_steps(first: &str, second: &str) -> Option<String> {
    let steps = format!(
        "          - run:\n              name: Write\n              command: {first}\n          - run:\n              \
         name: Run tests\n              command: {second}\n"
    );
    always_runs_warning(&fixture("", "", &steps))
}

#[test]
fn a_copy_from_a_bucket_into_the_project_is_a_write_for_later_steps() {
    for first in [
        "aws s3 sync s3://bucket/ tools/",
        "aws s3 cp --recursive s3://bucket/tools tools",
        "rclone copy remote:bucket tools",
        "rclone copyto remote:bucket/check.sh tools/check.sh",
        "azcopy copy https://example.com/c/check.sh tools/check.sh",
        "az storage blob download -c c -n check.sh -f tools/check.sh",
        "az storage blob download-batch -s c -d tools",
        "gsutil cp gs://bucket/check.sh tools/check.sh",
        "gcloud storage cp gs://bucket/check.sh tools/check.sh",
        "axel -o tools/check.sh https://example.com/check.sh",
    ] {
        let said =
            two_steps(first, "sh tools/check.sh").unwrap_or_else(|| panic!("{first}: no warning"));
        assert!(
            said.contains(UNNAMED) || said.contains(RUNS_WRITTEN),
            "{first}: {said}"
        );
    }
    for upload in [
        "aws s3 sync tools/ s3://bucket/",
        "rclone copy tools remote:bucket",
        "gsutil cp tools/check.sh gs://bucket/",
    ] {
        assert_eq!(two_steps(upload, "sh tools/check.sh"), None, "{upload}");
    }
}

/// A stand-in for each downloader on `sim`'s runner: it copies `served` to its last argument,
/// unless that's a bucket or URL (an upload).
fn stand_ins(sim: &mut cigen_mockci::Simulator, served: &Path) {
    let script = format!(
        "for last; do :; done\ncase \"$last\" in *://*) exit 0 ;; esac\ncp '{}' \"$last\"\n",
        served.display()
    );
    for name in ["aws", "rclone", "gsutil", "fetchtool"] {
        sim.provide_command(name, &script).unwrap();
    }
}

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

/// Whether the job's tests ran on each of two runs of the same commit, with what's served
/// changed between them.
fn runs_twice(setup: &str, test: &str) -> (bool, bool, String) {
    let served = tempfile::tempdir().unwrap();
    let file = served.path().join("gen.sh");
    std::fs::write(&file, "echo one\n").unwrap();
    let repo = repo_with(setup, test);
    let mut sim = simulator(&repo);
    stand_ins(&mut sim, &file);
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

#[test]
fn a_download_runs_again_when_what_it_fetches_changes() {
    for (setup, test) in [
        // Into the project, then run (#634's first example).
        ("aws s3 cp s3://bucket/gen.sh ci/gen.sh", "sh ci/gen.sh"),
        (
            "rclone copyto remote:bucket/gen.sh ci/gen.sh",
            "sh ci/gen.sh",
        ),
        // Outside the project, then read.
        ("gsutil cp gs://bucket/gen.sh ~/gen.sh", "cat ~/gen.sh"),
        // A program cigen doesn't model.
        (
            "fetchtool get https://example.com/gen.sh -o ci/gen.sh",
            "sh ci/gen.sh",
        ),
    ] {
        let (first, second, runs) = runs_twice(setup, test);
        assert!(first, "{setup}: the first run must run the tests\n{runs}");
        assert!(
            second,
            "{setup}: what it downloads changed, so the job must run again\n{runs}"
        );
    }
}

#[test]
fn an_upload_skips_the_second_time() {
    let (first, second, runs) =
        runs_twice("aws s3 cp ci/gen.sh s3://bucket/gen.sh", "sh ci/gen.sh");
    assert!(first, "{runs}");
    assert!(!second, "an upload changes nothing the job reads\n{runs}");
}
