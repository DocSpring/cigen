//! `scripts/changelog`: unreleased entries live in `changelog.d/`, one file per change, and a
//! release assembles them into `CHANGELOG.md` without touching the releases before it.

use crate::support;

use std::path::Path;
use std::process::Output;

fn changelog(dir: &Path, args: &[&str]) -> Output {
    std::process::Command::new("sh")
        .arg(support::repo_root().join("scripts/changelog"))
        .args(args)
        .current_dir(dir)
        .output()
        .expect("run sh")
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// A release directory: the repository's own `CHANGELOG.md` and the given fragments.
fn release_dir(fragments: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::copy(
        support::repo_root().join("CHANGELOG.md"),
        dir.path().join("CHANGELOG.md"),
    )
    .unwrap();
    std::fs::create_dir(dir.path().join("changelog.d")).unwrap();
    std::fs::write(dir.path().join("changelog.d/README.md"), "# How to\n").unwrap();
    for (name, text) in fragments {
        std::fs::write(dir.path().join("changelog.d").join(name), text).unwrap();
    }
    dir
}

/// Everything from the first release heading on.
fn releases(text: &str) -> &str {
    &text[text.find("\n## ").expect("a release") + 1..]
}

#[test]
fn assembling_lists_sections_in_order_and_keeps_earlier_releases_whole() {
    let dir = release_dir(&[
        (
            "b-replay.md",
            "### Commands\n\n- `cigen replay` reads more.\n  Second line.\n",
        ),
        (
            "a-skip.md",
            "### Skipping\n\n- A skip fix.\n\n### Docs\n\n- A docs fix.\n",
        ),
        ("c-skip.md", "### Skipping\n\n- Another skip fix.\n"),
        (
            "d-upgrade.md",
            "### Upgrading\n\n- Regenerate your workflows.\n",
        ),
    ]);
    let before = std::fs::read_to_string(dir.path().join("CHANGELOG.md")).unwrap();
    let output = changelog(dir.path(), &["assemble", "9.9.9"]);
    assert!(output.status.success(), "{}", stderr(&output));

    let after = std::fs::read_to_string(dir.path().join("CHANGELOG.md")).unwrap();
    let section = "## 9.9.9\n\n\
        ### Upgrading\n\n- Regenerate your workflows.\n\n\
        ### Skipping\n\n- A skip fix.\n- Another skip fix.\n\n\
        ### Commands\n\n- `cigen replay` reads more.\n  Second line.\n\n\
        ### Docs\n\n- A docs fix.\n\n";
    let header = &before[..before.len() - releases(&before).len()];
    assert_eq!(after, format!("{header}{section}{}", releases(&before)));

    // The fragments are gone; the README stays.
    let left: Vec<_> = std::fs::read_dir(dir.path().join("changelog.d"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(left, ["README.md"]);
}

#[test]
fn assembling_refuses_a_version_already_there_or_no_fragments() {
    let dir = release_dir(&[("a.md", "### Skipping\n\n- A fix.\n")]);
    let before = std::fs::read_to_string(dir.path().join("CHANGELOG.md")).unwrap();
    let output = changelog(dir.path(), &["assemble", "0.2.1"]);
    assert!(!output.status.success());
    assert!(stderr(&output).contains("already has a section for 0.2.1"));

    let empty = release_dir(&[]);
    let output = changelog(empty.path(), &["assemble", "9.9.9"]);
    assert!(!output.status.success());
    assert!(stderr(&output).contains("nothing to release"));
    for dir in [&dir, &empty] {
        let after = std::fs::read_to_string(dir.path().join("CHANGELOG.md")).unwrap();
        assert_eq!(after, before);
    }
}

#[test]
fn check_refuses_an_unreleased_section_and_a_malformed_fragment() {
    let good = release_dir(&[("a.md", "### Install\n\n- A fix.\n")]);
    let output = changelog(good.path(), &["check"]);
    assert!(output.status.success(), "{}", stderr(&output));

    let unreleased = release_dir(&[]);
    let path = unreleased.path().join("CHANGELOG.md");
    let text = std::fs::read_to_string(&path).unwrap();
    let text = text.replacen(
        "\n## ",
        "\n## Unreleased\n\n### Skipping\n\n- A fix.\n\n## ",
        1,
    );
    std::fs::write(&path, text).unwrap();
    let output = changelog(unreleased.path(), &["check"]);
    assert!(!output.status.success());
    // It says what to do, and lists the bullets to move under their headings.
    let why = stderr(&output);
    assert!(
        why.contains("move these bullets to changelog.d/<topic>.md under their ### heading"),
        "{why}"
    );
    assert!(why.contains("### Skipping\n\n- A fix.\n"), "{why}");

    for (text, why) in [
        ("### Features\n\n- A fix.\n", "unknown section \"Features\""),
        ("- A fix.\n", "text before the first"),
        ("## Skipping\n\n- A fix.\n", "text before the first"),
        ("### Skipping\n\nA fix.\n", "an entry starts with \"- \""),
        (
            "### Skipping\n\n#### More\n\n- A fix.\n",
            "only \"### <section>\" headings",
        ),
        ("### Skipping\n", "no entries"),
    ] {
        let dir = release_dir(&[("bad.md", text)]);
        let output = changelog(dir.path(), &["check"]);
        assert!(!output.status.success(), "{text:?}");
        assert!(
            stderr(&output).contains(why),
            "{text:?}: {}",
            stderr(&output)
        );
    }
}

/// The repository's own changelog and fragments, as CI's lint job checks them.
#[test]
fn the_repository_passes_its_own_check() {
    let output = changelog(&support::repo_root(), &["check"]);
    assert!(output.status.success(), "{}", stderr(&output));
}
