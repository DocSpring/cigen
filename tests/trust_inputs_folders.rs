//! #626 with #635: a folder a trusted step filled under a temporary root (`curl -o /tmp/dl/x.sh`)
//! is carried like a file it wrote by name, whether cigen reads the step whole, reads on past an
//! `eval`, or reads it line by line after a here-doc. A later step given the folder is refused
//! on its own.

mod support;

use support::fixture_repo::FixtureRepo;

const CURL: &str = "curl -fsSL -o /tmp/dl/x.sh https://example.com/x.sh";
const TRUST: &str = "\n            trust_inputs: the download is pinned by the inputs";

fn validate(first: &str) -> serde_json::Value {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
             inputs: ['src/**', 'tools/**']\n        steps:\n          - run: {first:?}{TRUST}\n          \
             - run: tools/check.sh /tmp/dl\n"
        ),
    )
    .write("src/lib.rs", "pub fn one() {}\n")
    .write("tools/check.sh", "ls \"$1\"\n");
    repo.commit("initial");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--format", "json"])
        .output()
        .unwrap();
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn a_folder_a_trusted_step_filled_is_carried() {
    for first in [
        CURL.to_string(),
        format!("eval \"$X\"; {CURL}"),
        format!("cat <<EOT > /tmp/note\nhi\nEOT\n{CURL}"),
    ] {
        let report = validate(&first);
        let paths: Vec<String> = (report["errors"].as_array().unwrap().iter())
            .map(|error| error["path"].to_string())
            .collect();
        assert_eq!(
            paths,
            [r#"["workflows","ci","jobs","test","steps","1"]"#],
            "{first}: {report}"
        );
    }
}
