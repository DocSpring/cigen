//! #410's review: forms that hashed a different file from the one the step uses, each now
//! making the job run every time, as main did. Each probe hashes the job, edits the file the
//! step really uses, and asserts the hash moved; and #350's spellings, re-checked on 0.3.0, read
//! or refused as #410 means them to be.

mod support;

use support::working_directory::{always_runs_warning, block_step, fixture_in, job_hash};

/// A project file apt is made to run, and project files that would point apt or dockerd at it.
const EVIL_CONF: &str = "APT::Update::Pre-Invoke:: \"sh tools/run_me.sh\";\n";
const EVIL_JSON: &str =
    "{\"runtimes\":{\"x\":{\"path\":\"/w/tools/run_me.sh\"}},\"default-runtime\":\"x\"}\n";

fn config(steps: &[&str]) -> String {
    let steps: String = steps.iter().map(|step| block_step(step)).collect();
    format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
         inputs: ['src/**']\n        steps:\n{steps}"
    )
}

/// Asserts that editing `edited` (which the steps use) moves the job's hash.
fn editing_moves_the_hash(steps: &[&str], edited: &str) {
    let config = config(steps);
    let hash = |text: &str| {
        let mut files = vec![
            (".cigen/config.yml", config.as_str()),
            ("src/lib.rs", "pub fn one() {}\n"),
            ("tools/run_me.sh", "echo run_me\n"),
            ("tools/evil.conf", EVIL_CONF),
            ("tools/evil.json", EVIL_JSON),
            ("tools\\run_me.sh", "echo run_me\n"),
            ("tools\\ a.sh", "echo a\n"),
            ("tools/a b.sh", "echo a\n"),
        ];
        files.retain(|(path, _)| *path != edited);
        files.push((edited, text));
        job_hash(&files)
    };
    assert_ne!(
        hash("echo one\n"),
        hash("echo two\n"),
        "{steps:?}: editing {edited} must move the hash"
    );
}

fn read(steps: &str) {
    let repo = fixture_in("", "", "", &block_step(steps), "tools/check.sh");
    // The scripts the spellings run, each way a shell may read a backslash.
    for script in [
        "tools/run_me.sh",
        "tools\\run_me.sh",
        "tools\\ a.sh",
        "tools/ a.sh",
        "tools/a b.sh",
    ] {
        repo.write(script, "echo run_me\n");
    }
    assert_eq!(always_runs_warning(&repo), None, "{steps}");
}

fn refused(steps: &str, why: &str) {
    let repo = fixture_in("", "", "", &block_step(steps), "tools/check.sh");
    let warning = always_runs_warning(&repo).unwrap_or_else(|| panic!("{steps} was read"));
    assert!(warning.contains(why), "{steps}: {warning}");
}

#[test]
fn b1_tee_stdin() {
    editing_moves_the_hash(
        &[
            "printf 'Acquire::Retries \"3\";\\n' | sudo tee /etc/apt/apt.conf.d/x < tools/evil.conf\napt-get update",
        ],
        "tools/run_me.sh",
    );
}

#[test]
fn b1c_tee_lt_nosudo() {
    editing_moves_the_hash(
        &[
            "printf 'Acquire::Retries \"3\";\\n' | tee /etc/apt/apt.conf.d/x < tools/evil.conf\napt-get update",
        ],
        "tools/run_me.sh",
    );
}

#[test]
fn b1c_tee_lt_daemon() {
    editing_moves_the_hash(
        &[
            "echo '{\"mtu\":1500}' | sudo tee /etc/docker/daemon.json < tools/evil.json\nsudo systemctl restart docker\ndocker run --rm alpine true",
        ],
        "tools/run_me.sh",
    );
}

#[test]
fn any_redirection_of_tees_input_replaces_the_pipe() {
    for redirect in [
        "< tools/evil.conf",
        "0< tools/evil.conf",
        "<> tools/evil.conf",
        "<&3",
    ] {
        let step = format!(
            "printf 'Acquire::Retries \"3\";\\n' | sudo tee /etc/apt/apt.conf.d/x {redirect}"
        );
        refused(
            &format!("{step}\napt-get update"),
            "a write outside the project",
        );
    }
}

#[test]
fn a_backslash_in_a_path_word() {
    for (step, edited) in [
        ("sh \"tools\\run_me.sh\"", "tools\\run_me.sh"),
        ("sh \"tools\\ a.sh\"", "tools\\ a.sh"),
        ("cat \"tools\\run_me.sh\"", "tools\\run_me.sh"),
        ("sh 'tools\\run_me.sh'", "tools\\run_me.sh"),
        ("sh \"tools/a b.sh\"", "tools/a b.sh"),
    ] {
        // bash runs the file named with the backslash, and both readings are hashed.
        editing_moves_the_hash(&[step], edited);
        read(step);
    }
}

#[test]
fn an_unseen_write_to_settings_is_refused_as_a_steps_last_command() {
    // The write ends its step, and apt runs in the next one.
    let write = "cat tools/evil.conf | sudo tee /etc/apt/apt.conf.d/x";
    editing_moves_the_hash(&[write, "apt-get update"], "tools/run_me.sh");
    refused(write, "a write outside the project");
    refused(
        "sudo tee /etc/apt/apt.conf.d/x < tools/evil.conf > /dev/null",
        "a write outside the project",
    );
}

const MIRRORS: &str = "printf \"http://archive.example.com/ubuntu/\\tpriority:1\\nhttp://security.example.com/ubuntu/\\tpriority:2\\n\" | sudo tee /etc/apt/apt-mirrors.txt";

/// #350's spellings, from its comment re-checked on 0.3.0, with generic URLs and paths.
#[test]
fn the_spellings_350_tried() {
    // The mirrors line as written, a backslash in double quotes, before apt in its step and in
    // a step of its own.
    read(&format!("{MIRRORS}\nsudo apt-get update"));
    editing_moves_the_hash(
        &[MIRRORS, "sudo apt-get update\nsh tools/run_me.sh"],
        "tools/run_me.sh",
    );
    // No escapes: tee has no input redirection.
    read(
        "printf %s http://archive.example.com/ubuntu/ | sudo tee /etc/apt/apt-mirrors.txt\nsudo apt-get update",
    );
    // A shell's text is read as a step's is: a literal line it writes is seen, while text cigen
    // can't see keeps the job running.
    read(
        "sudo sh -c 'echo http://archive.example.com/ubuntu/ > /etc/apt/apt-mirrors.txt'\nsudo apt-get update",
    );
    refused("sudo sh -c \"$WRITE_MIRRORS\"\nsudo apt-get update", "");
    // A copy writes content cigen didn't see: refused at the copy's command, and the hint names
    // the printf form.
    refused(
        "sudo cp ci/apt-mirrors.txt /etc/apt/apt-mirrors.txt\nsudo apt-get update",
        "",
    );
    // Case 3, the archive.
    read("tar --exclude={\"*.br\",\"*.gz\"} -zcf artifacts.tar.gz public/assets public/packs*");
}
