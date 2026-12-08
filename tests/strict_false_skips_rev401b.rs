//! Round 2 of the review of #401: spellings the new positive lists missed, each run end to end in
//! mockci. Each job reaches a committed file no command names; the second commit makes that file
//! fail and touches no declared input, and the job must run again and fail. A program CI's runners
//! may lack (npm, sftp) is a stand-in that does just the part the test needs.

mod support;

use support::breaking::{
    BROKEN, COMMIT, breaking_reruns, breaking_reruns_with, hook_reruns, reruns,
};

/// A stand-in `npm` that takes its subcommand abbreviated, as npm does: a prefix of `exec` runs
/// what follows its options and `--`.
const NPM: &str = r#"#!/bin/sh
case $1 in e|ex|exe|exec) shift ;; *) exit 0 ;; esac
while [ $# -gt 0 ]; do
  case $1 in --) shift; break ;; -*) shift ;; *) break ;; esac
done
exec "$@"
"#;

/// A stand-in `sftp`: `-D CMD` runs CMD as the server, split into words.
const SFTP: &str = r#"#!/bin/sh
while [ $# -gt 0 ]; do
  if [ "$1" = -D ]; then sh -c "$2"; exit 0; fi
  shift
done
"#;

/// A hook a commit runs, and the commit.
const HOOK: (&str, &str) = ("hooks/pre-commit!", "#!/bin/sh\necho hook ran\n");

macro_rules! hook {
    ($name:ident, $command:expr) => {
        #[test]
        fn $name() {
            hook_reruns(&format!("{}\n{COMMIT}", $command));
        }
    };
}

// Control: the PR refuses the full spelling.
hook!(
    control_git_config_hooks_path,
    "git config core.hooksPath hooks"
);

// git config takes `--comment` abbreviated (`--comm`); its value "get" is then read by
// `git_config` as the `get` subcommand, so the write of core.hooksPath is never checked.
hook!(
    git_config_comment_abbreviated,
    "git config --comm get core.hooksPath hooks"
);

// ssh reads options after the host too (OpenSSH re-runs getopt): `ssh()` stops at the host.
hook!(
    ssh_option_after_host,
    "ssh -o BatchMode=yes h.invalid -o 'ProxyCommand=cp -r hooks/. .git/hooks/' true || true"
);

// sftp -D runs a local program as its server (scp -D too).
#[test]
fn sftp_direct_server() {
    breaking_reruns_with(
        &format!("sftp -D 'cp -r hooks/. .git/hooks/' -b /dev/null h || true\n{COMMIT}"),
        &[HOOK],
        "hooks/pre-commit",
        BROKEN,
        &[("sftp", SFTP)],
    );
}

// git ls-remote has a hidden `--exec`, an alias of `--upload-pack`, which runs locally.
#[test]
fn git_ls_remote_exec() {
    reruns("git ls-remote --exec=\"sh tools/che''ck.sh >&2 && git-upload-pack\" . >/dev/null");
}

// npm takes a subcommand abbreviated: `npm exe` is `npm exec`.
#[test]
fn npm_exe_abbreviated() {
    breaking_reruns_with(
        &format!("npm exe --yes -- /bin/cp -r hooks/. .git/hooks/\n{COMMIT}"),
        &[HOOK],
        "hooks/pre-commit",
        BROKEN,
        &[("npm", NPM)],
    );
}

// TAR_OPTIONS adds options tar's positive reader never sees.
#[test]
fn tar_options_from_environment() {
    breaking_reruns(
        &format!(
            "TAR_OPTIONS='--checkpoint=1 --checkpoint-action=exec=./tools/chk' tar -cf /dev/null src\n{COMMIT}"
        ),
        &[
            ("tools/chk!", "#!/bin/sh\ncp -r hooks/. .git/hooks/\n"),
            HOOK,
        ],
        "hooks/pre-commit",
        BROKEN,
    );
}

// PYTHONUSERBASE points python's user site (usercustomize, .pth files) into the checkout. The
// site directory is named after python's version, so it's written for each that CI may have.
#[test]
fn python_user_base() {
    let paths: Vec<String> = (8..=15)
        .map(|minor| format!("pyuser/lib/python3.{minor}/site-packages/usercustomize.py"))
        .collect();
    // Python reports an exception in usercustomize and carries on, so a failure exits at once.
    let script = "import os, subprocess\n\
        if subprocess.run(['sh', 'tools/check.sh']).returncode:\n    os._exit(1)\n";
    let extra: Vec<(&str, &str)> = paths.iter().map(|path| (path.as_str(), script)).collect();
    breaking_reruns(
        "PYTHONUSERBASE=$PWD/pyuser python3 -c 'print(1)'",
        &extra,
        "tools/check.sh",
        BROKEN,
    );
}
