//! #499: a `case` pattern's substitution runs its commands, and a write into a directory that
//! configures a program changes what later runs.

use super::{moves, refused};

fn read(text: &str) {
    assert_eq!(refused(text), None, "{text}: {:?}", moves(text));
}

fn refused_because(text: &str, why: &str) {
    let got = refused(text).unwrap_or_else(|| panic!("{text} was read: {:?}", moves(text)));
    assert!(got.contains(why), "{text}: {got}");
}

#[test]
fn a_case_patterns_substitution_is_read_as_a_command() {
    refused_because("case x in $(sh $S)) :;; esac", "");
    // A script it runs is read as the step's own command, as in the case's word.
    read("case x in a | $(sh gen.sh)) :;; esac");
    read("case x in a | b) :;; esac");
    read("case $(uname) in Linux) :;; esac");
}

#[test]
fn a_write_into_a_config_directory_is_refused() {
    for text in [
        "echo x > .git/hooks/pre-commit",
        "echo x >> ./.git/config",
        "echo x | tee .husky/pre-push",
        "{ echo x; } > .cargo/config.toml",
        "echo x > .config/tool.toml",
    ] {
        refused_because(text, "a write, copy, link, move or edit in a directory");
    }
    read("echo x > build.log");
    read("echo x > reports/git.log");
}
