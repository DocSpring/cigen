//! An `if:` with text outside its `${{ }}` (`${{ a }} && ${{ b }}`) is a non-empty string to
//! GitHub, so always true: combined with a skip condition it would run a step cigen skipped.
//! `cigen generate` refuses it, on a step or a job, and says how to write it.

mod support;

use support::fixture_repo::FixtureRepo;

fn generate(skip: &str, job_if: &str, step_if: &str) -> std::process::Output {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n{skip}    jobs:\n      test:\n        image: rust:latest\n        inputs: ['src/**']\n{job_if}        steps:\n          - run:\n              name: Test\n              command: cargo test\n{step_if}"
        ),
    )
    .write("src/lib.rs", "v1");
    support::cigen()
        .args(["generate", "--config", "cigen.yml"])
        .current_dir(repo.path())
        .output()
        .unwrap()
}

fn refused(output: &std::process::Output) -> String {
    assert!(!output.status.success(), "{output:?}");
    String::from_utf8_lossy(&output.stderr).into_owned()
}

const MIXED: &str =
    "\"${{ github.event_name == 'push' }} && ${{ github.ref == 'refs/heads/main' }}\"";

#[test]
fn a_step_if_with_text_outside_its_expression_is_refused() {
    let stderr = refused(&generate("", "", &format!("              if: {MIXED}\n")));
    assert!(stderr.contains("always true"), "{stderr}");
    assert!(stderr.contains("one `${{ }}`"), "{stderr}");
    assert!(stderr.contains("job 'test'"), "{stderr}");
}

#[test]
fn a_job_if_with_text_outside_its_expression_is_refused() {
    for skip in ["", "    skip: planner\n"] {
        for condition in [MIXED, "\"success() || ${{ github.event_name == 'push' }}\""] {
            let job_if = format!("        github:\n          if: {condition}\n");
            let stderr = refused(&generate(skip, &job_if, ""));
            assert!(stderr.contains("always true"), "{skip}{condition}{stderr}");
            assert!(stderr.contains("job 'test'"), "{skip}{condition}{stderr}");
        }
    }
}

#[test]
fn one_whole_expression_or_none_is_accepted() {
    for condition in [
        "\"${{ github.event_name == 'push' && github.ref == 'refs/heads/main' }}\"",
        "\"github.event_name == 'push' && github.ref == 'refs/heads/main'\"",
        "\"${{ format('{0}}}', github.ref) == 'x' }}\"",
    ] {
        // The step reader refuses the last (`format('{0}}}', …)` reads as a quote that never
        // closes); set aside, it generates.
        let output = generate(
            "    strict_inputs: false\n    skip: planner\n",
            &format!("        github:\n          if: {condition}\n"),
            &format!("              if: {condition}\n"),
        );
        assert!(output.status.success(), "{condition}: {output:?}");
    }
}
