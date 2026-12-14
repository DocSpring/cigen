//! Every YAML example in the docs, the case studies, the compare pages and the README must do what the docs say: a
//! config loads and generates, an example of an error fails with that error. So the docs can't drift from the
//! schema. How a block says what it is: `tests/support/doc_examples.rs`. The site's own example
//! configs (`docs/src/examples/*.yml`, shown on the homepage) must generate too.

mod support;

use support::doc_examples::{Example, examples_in, markdown_files};

const DOCS_DIR: &str = "docs/src/content/docs";
const CASE_STUDIES_DIR: &str = "docs/src/content/case-studies";
const COMPARE_DIR: &str = "docs/src/content/compare";
const BLOG_DIR: &str = "docs/src/content/blog";
const SITE_EXAMPLES_DIR: &str = "docs/src/examples";

fn pages() -> Vec<(String, String)> {
    let root = support::repo_root();
    let mut files = markdown_files(&root.join(DOCS_DIR));
    assert!(!files.is_empty(), "no docs found in {DOCS_DIR}");
    files.extend(markdown_files(&root.join(CASE_STUDIES_DIR)));
    files.extend(markdown_files(&root.join(COMPARE_DIR)));
    files.extend(markdown_files(&root.join(BLOG_DIR)));
    files.push(root.join("README.md"));
    files
        .into_iter()
        .map(|path| {
            let text = std::fs::read_to_string(&path).expect("readable page");
            let name = path
                .strip_prefix(&root)
                .unwrap_or(&path)
                .display()
                .to_string();
            (name, text)
        })
        .collect()
}

fn site_examples() -> Vec<std::path::PathBuf> {
    let dir = support::repo_root().join(SITE_EXAMPLES_DIR);
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .expect("docs/src/examples exists")
        .map(|entry| entry.expect("readable entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "yml"))
        .collect();
    files.sort();
    assert!(!files.is_empty(), "no examples in {SITE_EXAMPLES_DIR}");
    files
}

/// The marker a docs page puts on a change that's on `main` but in no release yet. A release
/// removes every one (CLAUDE.md, Releases).
const UNRELEASED: &str = "(unreleased, on main)";

/// The unreleased entries in `changelog.d/`: every Markdown file but its README.
fn changelog_fragments() -> Vec<std::path::PathBuf> {
    let dir = support::repo_root().join("changelog.d");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .expect("changelog.d exists")
        .map(|entry| entry.expect("readable entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "md"))
        .filter(|path| !path.ends_with("README.md"))
        .collect();
    files.sort();
    files
}

/// A page's text with Markdown's line structure flattened: each line's indent and blockquote `>`
/// dropped, and every run of whitespace, newlines included, made one space. A marker split across
/// lines then still reads whole.
fn flattened(text: &str) -> String {
    let lines: Vec<&str> = text
        .lines()
        .map(|line| line.trim_start().trim_start_matches('>'))
        .collect();
    lines
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Each place a page has the marker's words without its exact brackets, with some text around it.
fn malformed_markers(text: &str) -> Vec<String> {
    let flat = flattened(text);
    let words = &UNRELEASED[1..UNRELEASED.len() - 1];
    flat.match_indices(words)
        .filter(|(at, _)| {
            !(flat[..*at].ends_with('(') && flat[at + words.len()..].starts_with(')'))
        })
        .map(|(at, _)| {
            let start = (0..=at.saturating_sub(40))
                .rev()
                .find(|i| flat.is_char_boundary(*i))
                .unwrap_or(0);
            flat[start..].chars().take(100).collect()
        })
        .collect()
}

#[test]
fn pages_mark_changes_unreleased_only_while_changelog_d_has_entries() {
    if !changelog_fragments().is_empty() {
        return;
    }
    let marked: Vec<String> = pages()
        .into_iter()
        .filter(|(_, text)| flattened(text).contains(UNRELEASED))
        .map(|(name, _)| name)
        .collect();
    assert!(
        marked.is_empty(),
        "changelog.d/ has no entries, so every change is released: remove \"{UNRELEASED}\" from {}",
        marked.join(", ")
    );
}

#[test]
fn every_unreleased_marker_is_written_exactly() {
    let malformed: Vec<String> = pages()
        .into_iter()
        .flat_map(|(name, text)| {
            malformed_markers(&text)
                .into_iter()
                .map(move |context| format!("{name}: …{context}…"))
        })
        .collect();
    assert!(
        malformed.is_empty(),
        "write the marker exactly \"{UNRELEASED}\", so a release finds it:\n{}",
        malformed.join("\n")
    );
}

#[test]
fn a_marker_split_across_lines_still_counts() {
    assert!(flattened("This section is new (unreleased,\n> on main).").contains(UNRELEASED));
    assert!(flattened("- the step (unreleased, on\n  main), so").contains(UNRELEASED));
    assert!(malformed_markers("- the step (unreleased, on\n  main), so").is_empty());
    let lost_bracket = malformed_markers("pinned to commits,\nunreleased, on main), so a workflow");
    assert_eq!(lost_bracket.len(), 1, "{lost_bracket:?}");
    assert!(lost_bracket[0].contains("commits, unreleased, on main)"));
}

/// Generates one example in a scratch project; returns a problem, if there is one.
/// The generated workflows under `out` that have a plan job.
fn planned_workflows(out: &std::path::Path) -> Vec<(String, String)> {
    walkdir::WalkDir::new(out)
        .sort_by_file_name()
        .into_iter()
        .filter_map(Result::ok)
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "yml"))
        .filter_map(|entry| {
            let text = std::fs::read_to_string(entry.path()).ok()?;
            text.contains("cigen plan --github-hashes")
                .then(|| (entry.path().display().to_string(), text))
        })
        .collect()
}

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
        (None, true) => planned_workflows(&project.path().join("out"))
            .into_iter()
            .find_map(|(path, text)| {
                support::plan_indexes::check(&format!("{}: {path}", example.origin), &text).err()
            }),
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
fn every_docs_example_does_what_the_docs_say() {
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
    for path in site_examples() {
        let text = std::fs::read_to_string(&path).expect("readable example");
        checked += 1;
        problems.extend(check(&Example {
            origin: path.display().to_string(),
            files: vec![("cigen.yml".to_string(), text)],
            expect_error: None,
        }));
    }
    assert!(checked > 0, "the docs have no config examples");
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

/// The patterns of a job's inputs, with `@group` references expanded.
fn expanded_inputs(config: &cigen::schema::CigenConfig, entries: &[String], out: &mut Vec<String>) {
    for entry in entries {
        match entry.strip_prefix('@') {
            Some(group) => expanded_inputs(config, &config.input_groups[group], out),
            None => out.push(entry.clone()),
        }
    }
}

#[test]
fn every_file_this_test_reads_is_an_input_of_cigens_test_job() {
    // cigen's own CI skips its `test` job when its inputs haven't changed. A page this test
    // reads that isn't an input would let a broken example skip: a false skip.
    let root = support::repo_root();
    let config = cigen::config::load(&root.join(".cigen")).expect("cigen's own config loads");
    let mut patterns = Vec::new();
    expanded_inputs(&config, &config.jobs["test"].inputs, &mut patterns);
    let mut inputs = std::collections::BTreeSet::new();
    for pattern in &patterns {
        inputs.extend(cigen::pathspec::list_files(&root, pattern).expect("pattern matches"));
    }
    let read = pages()
        .into_iter()
        .map(|(name, _)| std::path::PathBuf::from(name))
        .chain(
            site_examples()
                .into_iter()
                .chain(changelog_fragments())
                .map(|path| {
                    path.strip_prefix(&root)
                        .expect("examples and fragments are in the repository")
                        .to_path_buf()
                }),
        );
    let missing: Vec<String> = read
        .filter(|path| !inputs.contains(path))
        .map(|path| path.display().to_string())
        .collect();
    assert!(
        missing.is_empty(),
        "add these to the test job's inputs in .cigen/config.yml: {}",
        missing.join(", ")
    );
}
