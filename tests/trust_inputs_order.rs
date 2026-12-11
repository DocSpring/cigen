//! #595: a step refused only because an earlier step wrote a file cigen can't name is blamed on
//! that earlier step, where `trust_inputs` goes, and only steps that run after the write are
//! refused: a command's steps are read where the job calls it, not after the job's own steps.

mod support;

use support::fixture_repo::FixtureRepo;

/// The write cigen can't name: a copy to a name built from an expression.
const WRITE: &str = "cp tmp/flaky.json tmp/flaky-${{ job.check_run_id }}.json";

/// Commands whose steps run what a write could have replaced.
const COMMANDS: &str = "commands:\n  setup_git:\n    steps:\n      - run: git config --global user.email ci@example.com\n  \
                        install:\n    steps:\n      - run: make install\n";

fn config(steps: &[&str]) -> String {
    let steps: String = steps
        .iter()
        .map(|step| format!("          - {step}\n"))
        .collect();
    format!(
        "provider: github\n{COMMANDS}workflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
         inputs: ['src/**']\n        steps:\n{steps}"
    )
}

fn report_step(extra: &str) -> String {
    format!("name: Create flaky tests report\n            run: {WRITE}{extra}")
}

fn validate(config: &str) -> serde_json::Value {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config)
        .write("src/lib.rs", "pub fn one() {}\n");
    repo.commit("initial");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--format", "json"])
        .output()
        .unwrap();
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn an_unnamed_write_last_blames_nothing_before_it() {
    // The commands run before the write, though they're defined, and were read, apart.
    let report = validate(&config(&[
        "setup_git",
        "install",
        "run: make test",
        &report_step(""),
    ]));
    assert_eq!(report["valid"], true, "{report}");
    assert!(
        !report["warnings"].to_string().contains("job_never_skips"),
        "{report}"
    );
}

#[test]
fn a_step_after_an_unnamed_write_is_blamed_on_the_writer() {
    let report = validate(&config(&["setup_git", &report_step(""), "install"]));
    assert_eq!(report["valid"], false, "{report}");
    let errors = report["errors"].as_array().unwrap();
    assert_eq!(errors.len(), 1, "{report}");
    let error = &errors[0];
    let message = error["message"].as_str().unwrap();
    // The error names the step that wrote it, where the fix goes, and what it couldn't name.
    assert_eq!(
        error["path"].to_string(),
        r#"["workflows","ci","jobs","test","steps","1"]"#
    );
    assert!(
        message.contains("step 1 `Create flaky tests report`"),
        "{message}"
    );
    assert!(
        message.contains(&format!("it writes a file cigen can't name (`{WRITE}`)")),
        "{message}"
    );
    // Only the step after it is refused, not the command run before it.
    assert!(
        message.contains("step 0 (`make install`) of command `install`"),
        "{message}"
    );
    assert!(!message.contains("git config"), "{message}");
    assert!(
        error["suggestion"]
            .as_str()
            .unwrap()
            .contains("trust_inputs: \""),
        "{error}"
    );
    // Trusting the writer covers what it leaves behind.
    let trusted = validate(&config(&[
        "setup_git",
        &report_step("\n            trust_inputs: only an upload reads the report"),
        "install",
    ]));
    assert_eq!(trusted["valid"], true, "{trusted}");
}
