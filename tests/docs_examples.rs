//! Every YAML example in the README must do what it says: a config loads and generates, an
//! example of an error fails with that error. So the README can't drift from the schema. How a
//! block says what it is: `tests/support/doc_examples.rs`.

mod support;

use support::doc_examples::{Example, examples_in};

fn pages() -> Vec<(String, String)> {
    let root = support::repo_root();
    ["README.md"]
        .into_iter()
        .map(|name| {
            let text = std::fs::read_to_string(root.join(name)).expect("readable page");
            (name.to_string(), text)
        })
        .collect()
}

/// Generates one example in a scratch project; returns a problem, if there is one.
fn check(example: &Example) -> Option<String> {
    let project = tempfile::tempdir().expect("temp dir");
    for (path, text) in &example.files {
        let file = project.path().join(path);
        std::fs::create_dir_all(file.parent().expect("file has a parent")).expect("mkdir");
        std::fs::write(&file, text).expect("write example");
    }
    let config = if example.files.iter().any(|(path, _)| path == "cigen.yml") {
        project.path().join("cigen.yml")
    } else {
        project.path().join(".cigen")
    };
    let output = support::cigen()
        .current_dir(project.path())
        .arg("generate")
        .arg("--config")
        .arg(&config)
        .arg("--output")
        .arg(project.path().join("out"))
        .output()
        .expect("run cigen");
    let stderr = String::from_utf8_lossy(&output.stderr);
    match (&example.expect_error, output.status.success()) {
        (None, true) => None,
        (None, false) => Some(format!("{}: failed to generate:\n{stderr}", example.origin)),
        (Some(text), true) => Some(format!(
            "{}: should fail with `{text}`, but generated",
            example.origin
        )),
        (Some(text), false) if stderr.contains(text.as_str()) => None,
        (Some(text), false) => Some(format!(
            "{}: should fail with `{text}`, but failed with:\n{stderr}",
            example.origin
        )),
    }
}

#[test]
fn every_readme_example_does_what_it_says() {
    let mut problems = Vec::new();
    let mut checked = 0;
    for (page, text) in pages() {
        let found = examples_in(&page, &text);
        problems.extend(found.problems);
        for (origin, fragment) in &found.fragments {
            if let Err(error) = serde_yaml::from_str::<serde_yaml::Value>(fragment) {
                problems.push(format!("{origin}: not valid YAML: {error}"));
            }
        }
        for example in &found.examples {
            checked += 1;
            problems.extend(check(example));
        }
    }
    assert!(checked > 0, "the README has no config examples");
    assert!(problems.is_empty(), "{}", problems.join("\n\n"));
}

#[test]
fn blocks_say_what_they_are() {
    let page = "Intro\n\n```yaml\n# cigen.yml\nprovider: github\n```\n\n```yaml\n# .cigen/config.yml\nprovider: github\n```\n\n```yaml\n# .cigen/workflows/ci/jobs/test.yml\n# error: unknown key\nstpes: []\n```\n\n```sh\n# not yaml\n```\n\n```yaml\n# fragment\ninputs: ['src/**']\n```\n\n```yaml\nunmarked: true\n```\n";
    let found = examples_in("page.md", page);
    assert_eq!(found.examples.len(), 2);
    assert_eq!(found.examples[0].files[0].0, "cigen.yml");
    assert_eq!(found.examples[0].origin, "page.md:3");
    let split = &found.examples[1];
    assert_eq!(split.files.len(), 2);
    assert_eq!(split.expect_error.as_deref(), Some("unknown key"));
    assert_eq!(found.fragments.len(), 1);
    assert_eq!(found.problems.len(), 1);
    assert!(found.problems[0].starts_with("page.md:28"));
}

#[test]
fn a_repeated_path_starts_a_new_split_project() {
    let page = "```yaml\n# .cigen/config.yml\nprovider: github\n```\n```yaml\n# .cigen/config.yml\nprovider: circleci\n```\n";
    let found = examples_in("page.md", page);
    assert_eq!(found.examples.len(), 2);
}
