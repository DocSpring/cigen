//! #350's steps from a converted Rails config, which the strict reader refused though none runs a
//! script: apt's mirror list written through `sudo tee`, and an archive with brace-expanded
//! excludes and a glob. With them the job can skip (generate gives no warning), and the script
//! after them is still hashed. The steps aren't run here: they write to `/etc`.

mod support;

use support::working_directory::{always_runs_warning, block_step, fixture_in, job_hash};

const STEPS: &str = "printf \"https://archive.ubuntu.com/ubuntu/\\tpriority:1\\nhttps://security.ubuntu.com/ubuntu/\\tpriority:2\\n\" | sudo tee /etc/apt/apt-mirrors.txt\n\
sudo apt-get update\n\
tar --exclude={\"*.br\",\"*.gz\"} -zcf artifacts.tar.gz public/assets public/packs*\n\
bash tools/check.sh";

#[test]
fn mastodons_steps_leave_the_job_skippable() {
    let repo = fixture_in("", "", "", &block_step(STEPS), "tools/check.sh");
    assert_eq!(always_runs_warning(&repo), None);
}

#[test]
fn the_script_after_them_is_still_hashed() {
    let config = format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: rust:latest\n        \
         inputs: ['src/**']\n        steps:\n{}",
        block_step(STEPS)
    );
    let hash = |script: &str| {
        job_hash(&[
            (".cigen/config.yml", config.as_str()),
            ("src/lib.rs", "pub fn one() {}\n"),
            ("tools/check.sh", script),
        ])
    };
    assert_ne!(hash("echo one\n"), hash("echo two\n"));
}
