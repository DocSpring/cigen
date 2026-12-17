//! GitHub refuses a workflow file over 500 KB. Every job that checks its inputs installs cigen,
//! and the install script inlined in each of them once took a real repository's workflow to
//! 963 KB. Jobs share `.github/cigen/install.sh` instead, which `cigen generate` writes and
//! rewrites, and run their skip steps through cigen's skip actions (#628), so 200 jobs stay well
//! under the limit.

mod support;

use support::fixture_repo::FixtureRepo;

const JOBS: usize = 200;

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
fn two_hundred_jobs_stay_well_under_githubs_workflow_size_limit() {
    let repo = repo(JOBS);
    let workflow = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    // About 1,293 bytes a job (259 KB), `runner_speedups`' step and the check of `skip-start`
    // (about 300 bytes) included; before that check, about 970 (196 KB). With the skip steps
    // inline it was about 2.6 KB (524 KB, over the limit), and with the install script inlined too
    // about 5.3 KB.
    assert!(
        workflow.len() < 270_000,
        "{} bytes for {JOBS} jobs",
        workflow.len()
    );
    assert_eq!(
        workflow
            .matches("uses: ./.github/cigen/skip-start\n")
            .count(),
        JOBS
    );
    assert!(
        !workflow.contains("doesn't match its checksum"),
        "no job inlines the install script"
    );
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

/// `cigen generate` with the shape above, each job given 60 short `env:` settings to make it about
/// 2,796 bytes, so a couple of hundred jobs reach the limit. (A long command or step name does
/// too, but generates far slower.) It warns from 90% of GitHub's 512,000-byte limit (165 jobs,
/// 462,717 bytes) and refuses past the limit (183 jobs; 182 fit), writing no workflow GitHub
/// would refuse.
fn generate(jobs: usize, format: &[&str]) -> std::process::Output {
    let env: String = (0..60)
        .map(|index| format!("  SETTING_{index:03}: value\n"))
        .collect();
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n");
    for index in 0..jobs {
        repo.write(
            &format!(".cigen/workflows/ci/jobs/test_{index:03}.yml"),
            &format!(
                "inputs: [\"src/part_{index:03}/**\"]\nenv:\n{env}steps:\n  - run:\n      name: Run tests\n      command: make test PART={index:03}\n"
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
    assert!(generate(182, &[]).status.success(), "182 jobs fit");
    let output = generate(183, &[]);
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
    assert!(stderr.contains("(183 jobs)"), "{stderr}");
    // What the skip machinery takes of it, which `always_run: true` would drop.
    assert!(
        stderr.contains("The skip machinery of its 183 skippable jobs takes "),
        "{stderr}"
    );
    assert!(stderr.contains("over 512000 bytes"), "{stderr}");
    assert!(
        stderr.contains("`cigen generate --format json`"),
        "{stderr}"
    );
    assert!(!stderr.contains("cigen validate"), "{stderr}");

    let json = generate(183, &["--format", "json"]);
    let report: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
    let error = &report["errors"][0];
    assert_eq!(error["code"], "workflow_too_large", "{report}");
    assert_eq!(error["file"], ".cigen/workflows/ci", "{report}");
    let suggestion = error["suggestion"].as_str().unwrap();
    assert!(
        suggestion.starts_with("split its jobs into more than one workflow, by groups")
            && suggestion.contains("always_run: true"),
        "{report}"
    );
}

#[test]
fn a_workflow_near_the_limit_is_a_warning() {
    let below = generate(164, &[]);
    assert!(!String::from_utf8_lossy(&below.stderr).contains("warning:"));

    let near = generate(165, &[]);
    let stderr = String::from_utf8_lossy(&near.stderr);
    // The size moves with cigen's version, which every job's install step names, so the test
    // reads it rather than pinning it: past 90% of the limit and under it.
    let bytes: usize = stderr
        .split("warning: .github/workflows/ci.yml is ")
        .nth(1)
        .and_then(|rest| {
            rest.split(" bytes (165 jobs), 90% of the 512000 bytes")
                .next()
        })
        .and_then(|size| size.parse().ok())
        .unwrap_or_else(|| panic!("no size warning for 165 jobs: {stderr}"));
    assert!(
        (460_800..512_000).contains(&bytes),
        "{bytes} bytes: {stderr}"
    );

    let json = generate(165, &["--format", "json"]);
    let report: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(report["warnings"][0]["code"], "workflow_size", "{report}");
}
