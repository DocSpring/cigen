//! #440: `APT_CONFIG` names the file apt reads as its configuration, which can make apt run a
//! program (`APT::Update::Pre-Invoke`). Set to a project file, the job runs every time, as apt's
//! `-c` makes it; set to a file under a system or home directory, the job is read, as for the
//! other variables naming files a program reads (`LD_PRELOAD`).

mod support;

use support::working_directory::{always_runs_warning, block_step, fixture_in, job_hash};

const EVIL_CONF: &str = "APT::Update::Pre-Invoke:: \"sh tools/run_me.sh\";\n";

fn config(steps: &[&str]) -> String {
    let steps: String = steps.iter().map(|step| block_step(step)).collect();
    format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
         inputs: ['src/**']\n        steps:\n{steps}"
    )
}

/// Asserts that editing `tools/run_me.sh`, which apt runs, moves the job's hash.
fn editing_moves_the_hash(steps: &[&str]) {
    let config = config(steps);
    let hash = |text: &str| {
        job_hash(&[
            (".cigen/config.yml", config.as_str()),
            ("src/lib.rs", "pub fn one() {}\n"),
            ("tools/run_me.sh", text),
            ("tools/apt.conf", EVIL_CONF),
        ])
    };
    assert_ne!(
        hash("echo one\n"),
        hash("echo two\n"),
        "{steps:?}: editing tools/run_me.sh must move the hash"
    );
}

fn warning(step: &str) -> Option<String> {
    let repo = fixture_in("", "", "", &block_step(step), "tools/check.sh");
    always_runs_warning(&repo)
}

#[test]
fn apt_config_naming_a_project_file_keeps_the_job_running() {
    for steps in [
        &["APT_CONFIG=tools/apt.conf sudo -E apt-get update"][..],
        &["APT_CONFIG=\"$PWD/tools/apt.conf\" sudo -E apt-get update"],
        &["export APT_CONFIG=tools/apt.conf\nsudo -E apt-get update"],
        &["env APT_CONFIG=tools/apt.conf apt-get update"],
        &["sudo APT_CONFIG=tools/apt.conf apt-get update"],
        &[
            "echo \"APT_CONFIG=$PWD/tools/apt.conf\" >> \"$GITHUB_ENV\"",
            "sudo -E apt-get update",
        ],
        &[
            "echo APT_CONFIG=tools/apt.conf >> $GITHUB_ENV",
            "sudo -E apt-get update",
        ],
    ] {
        editing_moves_the_hash(steps);
        assert!(warning(steps[0]).is_some(), "{steps:?} was read");
    }
}

#[test]
fn apt_config_outside_the_project_is_read() {
    for step in [
        "APT_CONFIG=/opt/ci/apt.conf sudo -E apt-get update",
        "export APT_CONFIG=/opt/ci/apt.conf\nsudo -E apt-get update",
    ] {
        assert_eq!(warning(step), None, "{step}");
    }
}
