//! GitHub refuses a workflow file over 500 KB. Every job that checks its inputs installs cigen,
//! and the install script inlined in each of them once took a real repository's workflow to
//! 963 KB. Jobs share `.github/cigen/install.sh` instead, which `cigen generate` writes and
//! rewrites, so 190 jobs stay under the limit.

mod support;

use support::fixture_repo::FixtureRepo;

const JOBS: usize = 190;
const GITHUB_LIMIT: usize = cigen::workflow_size::LIMIT;

fn repo(jobs: usize) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n");
    for index in 0..jobs {
        repo.write(
            &format!(".cigen/workflows/ci/jobs/test_{index:03}.yml"),
            &format!(
                "inputs: [\"src/part_{index:03}/**\"]\nsteps:\n  - run:\n      name: Run tests\n      command: make test PART={index:03}\n"
            ),
        );
    }
    repo.generate();
    repo
}

#[test]
fn a_hundred_and_ninety_jobs_stay_under_githubs_workflow_size_limit() {
    let repo = repo(JOBS);
    let workflow = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    // About 2.6 KB a job (506 KB, which `cigen generate` warns about); with the scripts inlined it
    // was about 5.3 KB a job. Pinned actions (#32) added about 140 bytes a job.
    assert!(
        workflow.len() < GITHUB_LIMIT,
        "{} bytes for {JOBS} jobs",
        workflow.len()
    );
    assert_eq!(
        workflow
            .matches("sh \"$GITHUB_WORKSPACE/.github/cigen/install.sh\"")
            .count(),
        JOBS
    );
    assert!(!workflow.contains("sha256sum"), "no job inlines the script");
}

/// The script is generated: a hand edit is overwritten by the next `cigen generate`, and a
/// config with no job that installs cigen gets no script.
#[test]
fn generate_writes_the_script_only_when_a_job_runs_it_and_rewrites_it() {
    let repo = repo(1);
    let path = repo.path().join(".github/cigen/install.sh");
    let written = std::fs::read_to_string(&path).unwrap();
    assert!(written.contains("sha256sum"), "{written}");
    let attributes =
        std::fs::read_to_string(repo.path().join(".github/cigen/.gitattributes")).unwrap();
    assert!(attributes.contains("* text eol=lf"), "{attributes}");
    std::fs::write(&path, "echo trust me\n").unwrap();
    repo.generate();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), written);

    let plain = FixtureRepo::new();
    plain
        .write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "steps:\n  - run:\n      name: Run tests\n      command: make test\n",
        )
        .generate();
    assert!(!plain.path().join(".github/cigen").exists());
}

/// `cigen generate` with the shape above: about 2,660 bytes a job. It warns from 90% of GitHub's
/// 512,000-byte limit (174 jobs, 463,204 bytes) and refuses past the limit (193 jobs; 192 fit),
/// writing no workflow GitHub would refuse.
fn generate(jobs: usize, format: &[&str]) -> std::process::Output {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n");
    for index in 0..jobs {
        repo.write(
            &format!(".cigen/workflows/ci/jobs/test_{index:03}.yml"),
            &format!(
                "inputs: [\"src/part_{index:03}/**\"]\nsteps:\n  - run:\n      name: Run tests\n      command: make test PART={index:03}\n"
            ),
        );
    }
    let output = support::cigen()
        .args(["generate", "--config", ".cigen"])
        .args(format)
        .current_dir(repo.path())
        .output()
        .unwrap();
    let written = repo.path().join(".github/workflows/ci.yml").exists();
    assert_eq!(written, output.status.success(), "{output:?}");
    output
}

#[test]
fn a_workflow_over_githubs_limit_is_refused_and_not_written() {
    assert!(generate(192, &[]).status.success(), "192 jobs fit");
    let output = generate(193, &[]);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    // The error points at the config that defines the workflow, names the generated file once,
    // and says how to get it as data: `cigen validate` doesn't generate, so it never sees it.
    assert!(
        stderr.contains(
            "error: .cigen/workflows/ci: workflow `ci` would generate .github/workflows/ci.yml at "
        ),
        "{stderr}"
    );
    assert_eq!(
        stderr.matches(".github/workflows/ci.yml").count(),
        1,
        "{stderr}"
    );
    assert!(stderr.contains("(193 jobs)"), "{stderr}");
    assert!(stderr.contains("over 512000 bytes"), "{stderr}");
    assert!(
        stderr.contains("`cigen generate --format json`"),
        "{stderr}"
    );
    assert!(!stderr.contains("cigen validate"), "{stderr}");

    let json = generate(193, &["--format", "json"]);
    let report: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
    let error = &report["errors"][0];
    assert_eq!(error["code"], "workflow_too_large", "{report}");
    assert_eq!(error["file"], ".cigen/workflows/ci", "{report}");
    assert_eq!(
        error["suggestion"], "split its jobs into more than one workflow",
        "{report}"
    );
}

#[test]
fn a_workflow_near_the_limit_is_a_warning() {
    let below = generate(173, &[]);
    assert!(!String::from_utf8_lossy(&below.stderr).contains("warning:"));

    let near = generate(174, &[]);
    let stderr = String::from_utf8_lossy(&near.stderr);
    assert!(
        stderr.contains(
            "warning: .github/workflows/ci.yml is 463204 bytes (174 jobs), 90% of the 512000 bytes"
        ),
        "{stderr}"
    );

    let json = generate(174, &["--format", "json"]);
    let report: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(report["warnings"][0]["code"], "workflow_size", "{report}");
}
