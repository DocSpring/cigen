//! #410's second review: a write of content cigen didn't see to a file outside the project is
//! refused wherever it is in the job, however its path is spelled, since a later step may run a
//! program that reads it (apt's configuration and sources, a program on `PATH`, a shell's rc
//! file). Only a log or report in a temporary folder, or directly in the home directory, is
//! written freely, and a step that later points a program at one is refused or hashed.

mod support;

use support::working_directory::{always_runs_warning, block_step, fixture_in, job_hash};

const OUTSIDE: &str = "a write outside the project";

/// A project file apt is made to run, a source list trusting a project folder, and a fake apt.
const EVIL_CONF: &str = "APT::Update::Pre-Invoke:: \"sh tools/run_me.sh\";\n";
const EVIL_LIST: &str = "deb [trusted=yes] file:/home/runner/work/x/x/tools ./\n";
const FAKE_APT: &str = "#!/bin/sh\nsh tools/run_me.sh\n";

fn config(steps: &[&str]) -> String {
    let steps: String = steps.iter().map(|step| block_step(step)).collect();
    format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
         inputs: ['src/**']\n        steps:\n{steps}"
    )
}

/// Asserts that editing `tools/run_me.sh`, which the steps end up running, moves the job's hash.
fn editing_moves_the_hash(steps: &[&str]) {
    let config = config(steps);
    let hash = |text: &str| {
        job_hash(&[
            (".cigen/config.yml", config.as_str()),
            ("src/lib.rs", "pub fn one() {}\n"),
            ("tools/run_me.sh", text),
            ("tools/evil.conf", EVIL_CONF),
            ("tools/evil.list", EVIL_LIST),
            ("tools/fake-apt", FAKE_APT),
        ])
    };
    assert_ne!(
        hash("echo one\n"),
        hash("echo two\n"),
        "{steps:?}: editing tools/run_me.sh must move the hash"
    );
}

fn warning(steps: &str) -> Option<String> {
    let repo = fixture_in("", "", "", &block_step(steps), "tools/check.sh");
    always_runs_warning(&repo)
}

fn refused(step: &str) {
    let warning = warning(step).unwrap_or_else(|| panic!("{step} was read"));
    // A path built from a variable is refused as one before it's read as a target.
    let reason = if step.contains('$') { "" } else { OUTSIDE };
    assert!(warning.contains(reason), "{step}: {warning}");
}

/// The review's probes: each wrote apt's settings, its sources or a program on `PATH` from a
/// project file, and apt ran in the next step.
#[test]
fn t4_writes_outside_the_project_are_refused_however_spelled() {
    for (write, then) in [
        (
            "cat tools/evil.conf | sudo tee /etc/apt/apt.conf",
            "sudo apt-get update",
        ),
        (
            "cat tools/evil.conf | sudo tee /etc/apt/apt.conf > /dev/null",
            "sudo apt-get update",
        ),
        (
            "cat tools/evil.conf | sudo tee /etc/apt/./apt.conf.d/99x",
            "sudo apt-get update",
        ),
        (
            "cat tools/evil.conf | sudo tee /etc/apt/apt.conf.d/../apt.conf.d/99x",
            "sudo apt-get update",
        ),
        (
            "cat tools/evil.conf | sudo tee /etc//apt/apt.conf.d/99x",
            "sudo apt-get update",
        ),
        (
            "cat tools/evil.conf | sudo tee /etc/apt/apt.conf.d//99x",
            "sudo apt-get update",
        ),
        (
            "cat tools/evil.conf | sudo tee /etc/apt/apt.conf.d/.x",
            "sudo apt-get update",
        ),
        (
            "cat tools/evil.list | sudo tee /etc/apt/sources.list",
            "sudo apt-get update",
        ),
        (
            "cat tools/evil.list | sudo tee -a /etc/apt/sources.list",
            "sudo apt-get update",
        ),
        (
            "cat tools/evil.list | sudo tee /etc/apt/sources.list.d/x.sources",
            "sudo apt-get update",
        ),
        (
            "cat tools/fake-apt | sudo tee /usr/local/bin/apt-get",
            "apt-get update",
        ),
        (
            "sudo bash -c 'cat tools/evil.conf > /etc/apt/apt.conf'",
            "sudo apt-get update",
        ),
        (
            "cat tools/evil.conf | tee /etc/apt/apt.conf",
            "sudo apt-get update",
        ),
        (
            "sudo tee /etc/apt/apt.conf < tools/evil.conf",
            "sudo apt-get update",
        ),
        (
            "sudo cp tools/fake-apt /usr/local/bin/apt-get",
            "apt-get update",
        ),
        (
            "sudo install tools/fake-apt /usr/bin/apt-get",
            "apt-get update",
        ),
        ("cp tools/fake-apt ~/.local/bin/apt-get", "apt-get update"),
        ("cp tools/fake-apt \"$HOME/bin/apt-get\"", "apt-get update"),
        (
            "cat tools/fake-apt > \"$TOOLS_DIR/apt-get\"",
            "apt-get update",
        ),
    ] {
        editing_moves_the_hash(&[write, then]);
        refused(write);
    }
}

/// Files in the home directory decide what later commands run: shell rc files, `PATH`
/// directories, every dotfile and dot directory. None takes a write cigen didn't see.
#[test]
fn home_dotfiles_and_path_directories_are_refused() {
    for target in [
        "~/.bashrc",
        "~/.profile",
        "~/.bash_profile",
        "~/.zshrc",
        "~/.zshenv",
        "~/.local/bin/x.log",
        "~/bin/x.log",
        "~/.config/x/settings.log",
        "~/.npmrc",
        "~/.yarnrc.yml",
        "~/.gitconfig",
        "~/.ssh/config",
        "~/.cargo/config.toml",
        "~/.pip/pip.conf",
        "~/.docker/config.json",
        "~/.netrc",
        "~/./.bashrc",
        "~/x/../.bashrc",
        "$HOME/.bashrc",
        "\"$HOME/.bashrc\"",
        "/home/runner/.bashrc",
        "~/x.log/../.bashrc",
    ] {
        refused(&format!("cat tools/evil.conf >> {target}"));
    }
}

/// A log in a temporary folder or directly in the home directory is still written freely; a
/// write cigen saw to a system file it allows still is.
#[test]
fn logs_outside_the_project_stay_readable() {
    for step in [
        "cargo test 2>&1 | tee /tmp/test.log",
        "cargo test > \"$RUNNER_TEMP/test.log\"",
        "cargo test | tee ~/test.log",
        "echo done >> /tmp/./build.log",
        "printf 'Acquire::Retries \"3\";\\n' | sudo tee /etc/apt/apt.conf.d/80-retries",
    ] {
        assert_eq!(warning(step), None, "{step}");
    }
}

/// A later step that points a program at a file written outside the project runs what that
/// file says, and a project file copied there may name another (`sh tools/run_me.sh`), which
/// cigen never sees: the job is refused or `tools/run_me.sh` is hashed.
#[test]
fn a_later_step_pointing_a_program_at_a_temporary_file() {
    for file in ["/tmp/x.log", "~/x.log", "\"$RUNNER_TEMP/x.log\""] {
        for (source, then) in [
            ("tools/fake-apt", format!("sh {file}")),
            ("tools/fake-apt", format!("bash {file}")),
            ("tools/fake-apt", format!("source {file}")),
            ("tools/fake-apt", format!(". {file}")),
            ("tools/evil.conf", format!("sudo apt-get -c {file} update")),
            (
                "tools/evil.conf",
                format!("APT_CONFIG={file} sudo -E apt-get update"),
            ),
            (
                "tools/evil.conf",
                format!("echo APT_CONFIG={file} >> \"$GITHUB_ENV\"\nsudo -E apt-get update"),
            ),
        ] {
            for write in [
                format!("cat {source} > {file}"),
                format!("cp {source} {file}"),
            ] {
                editing_moves_the_hash(&[&write, &then]);
            }
        }
    }
}

/// The name a copy writes is carried as a redirection's is: the later step running it is refused.
#[test]
fn a_copy_to_a_temporary_file_then_running_it_is_refused() {
    let steps = format!(
        "{}{}",
        block_step("cp tools/x.log /tmp/x.log"),
        block_step("sh /tmp/x.log")
    );
    let repo = fixture_in("", "", "", &steps, "tools/x.log");
    let warning = always_runs_warning(&repo).expect("the job always runs");
    assert!(warning.contains("sh /tmp/x.log"), "{warning}");
    // Without the copy, nothing the job wrote is read. (Running any script from a temporary
    // directory is refused since round 4: a cache or an artifact may have filled it.)
    let steps = format!(
        "{}{}",
        block_step("cp tools/x.log out.log"),
        block_step("grep -c error /tmp/x.log")
    );
    let repo = fixture_in("", "", "", &steps, "tools/x.log");
    assert_eq!(always_runs_warning(&repo), None);
}
