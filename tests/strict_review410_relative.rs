//! #410's third review: a write cigen can't place is outside the project whatever its spelling,
//! a relative path that climbs out of the checkout included; a write through a symbolic link out
//! of the project is refused; and anything but a dotfile in or under a temporary directory is
//! written freely, its name carried into the job's later steps, which may not run it.

mod support;

use support::fixture_repo::FixtureRepo;
use support::working_directory::{always_runs_warning, block_step, fixture_in};

const EVIL_CONF: &str = "APT::Update::Pre-Invoke:: \"sh tools/run_me.sh\";\n";
const FAKE_APT: &str = "#!/bin/sh\nsh tools/run_me.sh\n";
const GITCONFIG: &str = "[core]\n\tfsmonitor = tools/run_me.sh\n";

fn config(steps: &[&str]) -> String {
    let steps: String = steps.iter().map(|step| block_step(step)).collect();
    format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
         inputs: ['src/**']\n        steps:\n{steps}"
    )
}

/// The job's hash with `tools/run_me.sh` holding `script`, and `links` committed.
fn hash(steps: &[&str], script: &str, links: &[(&str, &str)]) -> String {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &config(steps))
        .write("src/lib.rs", "pub fn one() {}\n")
        .write("tools/run_me.sh", script)
        .write("tools/evil.conf", EVIL_CONF)
        .write("tools/fake-apt", FAKE_APT)
        .write("tools/gitcfg", GITCONFIG);
    for (link, target) in links {
        std::os::unix::fs::symlink(target, repo.path().join(link)).unwrap();
    }
    repo.commit("initial");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// Editing `tools/run_me.sh`, which the steps end up running, moves the job's hash.
fn editing_moves_the_hash(steps: &[&str], links: &[(&str, &str)]) {
    assert_ne!(
        hash(steps, "echo one\n", links),
        hash(steps, "echo two\n", links),
        "{steps:?}: editing tools/run_me.sh must move the hash"
    );
}

fn read(step: &str) {
    let repo = fixture_in("", "", "", &block_step(step), "tools/check.sh");
    assert_eq!(always_runs_warning(&repo), None, "{step}");
}

const UP: &str = "../../../../../..";

#[test]
fn a_relative_target_that_leaves_the_project_is_outside() {
    for (write, then) in [
        (
            format!("cat tools/evil.conf | sudo tee {UP}/etc/apt/apt.conf.d/99x"),
            "sudo apt-get update",
        ),
        (
            format!("cat tools/evil.conf | sudo tee {UP}/etc/apt/apt.conf.d/99x > /dev/null"),
            "sudo apt-get update",
        ),
        (
            format!("cat tools/evil.conf | sudo tee ./{UP}/etc/apt/apt.conf.d/99x"),
            "sudo apt-get update",
        ),
        (
            format!("cat tools/evil.conf | sudo tee -a {UP}/etc/apt/sources.list"),
            "sudo apt-get update",
        ),
        (
            format!("cat tools/evil.conf > {UP}/etc/apt/apt.conf.d/99x"),
            "sudo apt-get update",
        ),
        (
            format!("sudo dd if=tools/evil.conf of={UP}/etc/apt/apt.conf.d/99x"),
            "sudo apt-get update",
        ),
        (
            format!("sudo sh -c 'cat tools/evil.conf > {UP}/etc/apt/apt.conf.d/99x'"),
            "sudo apt-get update",
        ),
        (
            "cat tools/gitcfg | tee ../../../.gitconfig".to_string(),
            "git status",
        ),
        (
            "cat tools/gitcfg | tee ./../../../.gitconfig".to_string(),
            "git status",
        ),
        (
            "cat tools/gitcfg > x/../../../../.gitconfig".to_string(),
            "git status",
        ),
    ] {
        editing_moves_the_hash(&[&write, then], &[]);
    }
}

#[test]
fn a_write_through_a_link_out_of_the_project() {
    let dir = [("tools/aptd", "/etc/apt/apt.conf.d")];
    let file = [("tools/x.log", "/etc/apt/apt.conf.d/99x")];
    let relative = [("tools/x.log", "../../../../../../etc/apt/apt.conf.d/99x")];
    editing_moves_the_hash(
        &[
            "cat tools/evil.conf | sudo tee tools/aptd/99x",
            "sudo apt-get update",
        ],
        &dir,
    );
    for links in [&file[..], &relative] {
        editing_moves_the_hash(
            &[
                "cat tools/evil.conf | sudo tee tools/x.log",
                "sudo apt-get update",
            ],
            links,
        );
        editing_moves_the_hash(
            &["cat tools/evil.conf | sudo tee tools/x.log\nsudo apt-get update"],
            links,
        );
        editing_moves_the_hash(
            &["cat tools/evil.conf > tools/x.log", "sudo apt-get update"],
            links,
        );
    }
}

/// Standard CI writes into a temporary directory are read.
#[test]
fn anything_but_a_dotfile_in_a_temporary_directory_is_written_freely() {
    for step in [
        "echo x > /tmp/marker",
        "cargo test > /tmp/report.json",
        "cargo test > /tmp/junit.xml",
        "cp target/foo /tmp/",
        "mkdir -p /tmp/artifacts && cp coverage.xml /tmp/artifacts/",
        "rsync -a public/ /tmp/o/",
        "tar -C /tmp -xzf site.tgz",
        "cargo test > \"$RUNNER_TEMP/results/out\"",
    ] {
        read(step);
    }
}

#[test]
fn a_dotfile_in_a_temporary_directory_is_refused() {
    for step in [
        "echo x > /tmp/.bashrc",
        "cp tools/gitcfg /tmp/.config/git/config",
    ] {
        let repo = fixture_in("", "", "", &block_step(step), "tools/check.sh");
        assert!(always_runs_warning(&repo).is_some(), "{step} was read");
    }
}

/// A later step that runs, sources or points a program at what such a write left is refused.
#[test]
fn a_later_step_using_a_widened_write() {
    for (write, then) in [
        ("cp tools/fake-apt /tmp/", "sh /tmp/fake-apt"),
        ("cp tools/fake-apt /tmp/", "cd /tmp && sh fake-apt"),
        (
            "mkdir -p /tmp/a && cp tools/fake-apt /tmp/a/",
            "sh /tmp/a/fake-apt",
        ),
        (
            "cat tools/fake-apt > /tmp/report.json",
            "sh /tmp/report.json",
        ),
        (
            "cat tools/fake-apt > /tmp/report.json",
            ". /tmp/report.json",
        ),
        (
            "cat tools/evil.conf > /tmp/junit.xml",
            "sudo apt-get -c /tmp/junit.xml update",
        ),
        ("tar -C /tmp -xzf tools/a.tgz", "sh /tmp/fake-apt"),
        ("rsync -a tools/ /tmp/o/", "sh /tmp/o/fake-apt"),
        (
            "cp tools/fake-apt \"$RUNNER_TEMP/\"",
            "sh \"$RUNNER_TEMP/fake-apt\"",
        ),
    ] {
        editing_moves_the_hash(&[write, then], &[]);
    }
}
