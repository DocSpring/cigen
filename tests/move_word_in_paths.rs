//! A move word inside a URL or a path (`my-cd-tool`, `/opt/source-files`) isn't a command: the
//! step is read, and the config validates and generates (#941).

mod support;

use support::fixture_repo::FixtureRepo;

#[test]
fn a_move_word_inside_a_url_or_path_generates() {
    for command in [
        "echo https://example.com/my-cd-tool",
        "ls build/my-cd-tool",
        "echo /opt/source-files",
    ] {
        let repo = FixtureRepo::new();
        repo.write(
            ".cigen/config.yml",
            &format!(
                "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
                 image: ubuntu-latest\n        inputs: ['src/**']\n        steps:\n          \
                 - run: {command}\n"
            ),
        )
        .write("src/lib.rs", "pub fn one() {}\n");
        repo.commit("a job");
        for args in [&["validate"][..], &["generate"][..]] {
            let output = (support::cigen().current_dir(repo.path()))
                .args(args)
                .output()
                .unwrap();
            assert!(output.status.success(), "{command} {args:?}: {output:?}");
        }
    }
}

/// A real move word is still refused.
#[test]
fn a_move_word_as_a_command_is_still_refused() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
         image: ubuntu-latest\n        inputs: ['src/**']\n        steps:\n          \
         - run: x=1 cd \"$(echo tools)\" && make\n",
    )
    .write("src/lib.rs", "pub fn one() {}\n");
    repo.commit("a job");
    let output = (support::cigen().current_dir(repo.path()))
        .args(["validate"])
        .output()
        .unwrap();
    assert!(!output.status.success(), "{output:?}");
}
