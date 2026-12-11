//! #667's downloads with `trust_inputs` on the step that downloads: trust covers that step's own
//! reads, never the file it writes, so the step that runs the download is refused, or the job runs
//! again when what the server holds changes.

mod support;

use support::fixture_repo::FixtureRepo;
use support::skip::{TEST_STEP, WORKFLOW, push, simulator};

/// Each case: the trusted setup step, the step after it, the stand-in program and where it writes.
const CASES: [(&str, &str, &str, &str); 18] = [
    // #680: a `file://` destination is a local path, and one may climb out of the project.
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
    (
        "aws s3 cp s3://b/gen.sh $GITHUB_WORKSPACE/../gen.sh",
        "sh ../gen.sh",
        "aws",
        "$GITHUB_WORKSPACE/../gen.sh",
    ),
    (
        "gsutil cp gs://b/gen.sh $GITHUB_WORKSPACE/../gen.sh",
        "sh ../gen.sh",
        "gsutil",
        "$GITHUB_WORKSPACE/../gen.sh",
    ),
    (
        "curl -fsSLO https://example.com/gen.sh",
        "sh gen.sh",
        "curl",
        "gen.sh",
    ),
    (
        "wget -q https://example.com/gen.sh",
        "sh gen.sh",
        "wget",
        "gen.sh",
    ),
    (
        "aws s3 cp s3://bucket/gen.sh ci/gen.sh",
        "sh ci/gen.sh",
        "aws",
        "ci/gen.sh",
    ),
    (
        "rclone copyto remote:bucket/gen.sh ci/gen.sh",
        "sh ci/gen.sh",
        "rclone",
        "ci/gen.sh",
    ),
    (
        "gsutil cp gs://bucket/gen.sh ~/gen.sh",
        "sh ~/gen.sh",
        "gsutil",
        "$HOME/gen.sh",
    ),
    (
        "gsutil cp -p gs://b/gen.sh ci/gen.sh",
        "sh ci/gen.sh",
        "gsutil",
        "ci/gen.sh",
    ),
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
        "fetchtool -qO ci/gen.sh https://example.com/gen.sh",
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
        "npx degit --force https://github.com/o/r ci",
        "sh ci/gen.sh",
        "npx",
        "ci/gen.sh",
    ),
    (
        "wget2 https://example.com/gen.sh",
        "sh gen.sh",
        "wget2",
        "gen.sh",
    ),
    (
        "az storage copy -s https://example.com/gen.sh -d ci/gen.sh",
        "sh ci/gen.sh",
        "az",
        "ci/gen.sh",
    ),
    (
        "az storage blob download -c c -n x -fci/gen.sh",
        "sh ci/gen.sh",
        "az",
        "ci/gen.sh",
    ),
];

/// The repository, or the refusal `generate` gave.
fn repo_with(setup: &str, test: &str) -> Result<FixtureRepo, String> {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    skip: in_job\n    jobs:\n      \
             test:\n        image: rust:latest\n        inputs: ['src/**', 'ci/**']\n        \
             steps:\n          - run: {{ name: Set up, command: '{setup}' }}\n            \
             trust_inputs: it reads only what the inputs hold\n          \
             - run: {{ name: Run tests, command: '{test}' }}\n"
        ),
    )
    .write("ci/gen.sh", "echo committed\n")
    .write("src/lib.rs", "pub fn one() {}\n");
    repo.try_generate()?;
    Ok(repo)
}

#[test]
fn a_trusted_download_is_refused_later_or_runs_again() {
    for (setup, test, program, written) in CASES {
        let repo = match repo_with(setup, test) {
            Ok(repo) => repo,
            Err(error) => {
                assert!(support::says_refused(&error), "{setup}: {error}");
                continue;
            }
        };
        let served = tempfile::tempdir().unwrap();
        let file = served.path().join("gen.sh");
        std::fs::write(&file, "echo one\n").unwrap();
        let mut sim = simulator(&repo);
        let script = format!("cp '{}' \"{written}\"\n", file.display());
        sim.provide_command(program, &script).unwrap();
        let sha = repo.commit("initial");
        let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
        std::fs::write(&file, "echo two\n").unwrap();
        let second = sim.run(WORKFLOW, &push(&sha)).unwrap();
        assert!(first.job("test").ran(TEST_STEP), "{setup}\n{first}");
        assert!(
            second.job("test").ran(TEST_STEP),
            "{setup}: what it downloads changed, so the job must run again\n{second}"
        );
    }
}
