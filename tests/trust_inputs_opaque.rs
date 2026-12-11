//! #626 with #602: a trusted step that may write into the project where cigen can't tell what
//! (`aws s3 sync s3://b/ ci/`) still leaves that for later steps. No step records it as a writer,
//! so the step that writes such text into a system file holds the refusal, and the trust for it.

mod support;

use support::fixture_repo::FixtureRepo;

const SYNC: &str = "run: aws s3 sync s3://b/ ci/ && eval \"$X\"";
const HOSTS: &str = "run: cat ci/hosts >> /etc/hosts";
const TRUST: &str = "\n            trust_inputs: the inputs hold what it reads";

fn validate(steps: &[String]) -> serde_json::Value {
    let steps: String = steps
        .iter()
        .map(|step| format!("          - {step}\n"))
        .collect();
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
             inputs: ['src/**', 'ci/**']\n        steps:\n{steps}"
        ),
    )
    .write("src/lib.rs", "pub fn one() {}\n")
    .write("ci/hosts", "127.0.0.1 db.local\n");
    repo.commit("initial");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--format", "json"])
        .output()
        .unwrap();
    serde_json::from_slice(&output.stdout).unwrap()
}

fn error_paths(report: &serde_json::Value) -> Vec<String> {
    (report["errors"].as_array().unwrap().iter())
        .map(|error| error["path"].to_string())
        .collect()
}

#[test]
fn the_step_after_a_trusted_unmodelled_write_holds_its_own_refusal() {
    let report = validate(&[format!("{SYNC}{TRUST}"), HOSTS.to_string()]);
    assert_eq!(
        error_paths(&report),
        [r#"["workflows","ci","jobs","test","steps","1"]"#],
        "{report}"
    );
}

#[test]
fn trusting_that_step_too_lets_the_job_skip() {
    let report = validate(&[format!("{SYNC}{TRUST}"), format!("{HOSTS}{TRUST}")]);
    assert_eq!(report["errors"], serde_json::json!([]), "{report}");
    assert_eq!(report["valid"], true, "{report}");
}
