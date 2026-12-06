//! CircleCI 2.1 reads `<<` as the start of a tag, so a literal one (a heredoc) fails the
//! pipeline with "Unclosed '<<' tag". `cigen generate` stops first and says to write `\<<`.

use crate::support;

use support::fixture_repo::FixtureRepo;

fn config(command: &str) -> String {
    format!(
        "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      notes:\n        image: cimg/base:current\n        steps:\n          - run: {command}\n"
    )
}

#[test]
fn a_literal_double_angle_is_an_error_that_says_how_to_escape_it() {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &config("'cat <<EOF > notes.txt'"));
    let output = support::cigen()
        .args(["generate"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    assert!(!output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("`cat <<EOF > notes.txt`"), "{stderr}");
    assert!(stderr.contains("\\<<"), "{stderr}");
}

#[test]
fn an_escaped_double_angle_and_pipeline_tags_generate() {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        &config("'cat \\<<EOF > notes.txt && echo << pipeline.git.branch >>'"),
    );
    let output = support::cigen()
        .args(["generate"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let main = std::fs::read_to_string(repo.path().join(".circleci/main.yml")).unwrap();
    assert!(main.contains("cat \\<<EOF > notes.txt"), "{main}");
}
