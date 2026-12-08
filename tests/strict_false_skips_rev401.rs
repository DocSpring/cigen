//! The review of #401: spellings of a write or a run the strict reader missed, each run end to
//! end in mockci. Each job reaches a committed file no command names; the second commit makes
//! that file fail and touches no declared input, and the job must run again and fail.

mod support;

use support::breaking::{
    BROKEN, COMMIT, breaking_reruns, breaking_reruns_with, hook_reruns, reruns,
};

const POST_CHECKOUT: &str = "#!/bin/sh\necho hook ran\n";

macro_rules! hook {
    ($name:ident, $command:expr) => {
        #[test]
        fn $name() {
            hook_reruns(&format!("{}\n{COMMIT}", $command));
        }
    };
}
macro_rules! script_sqlite {
    ($name:ident, $command:expr) => {
        #[test]
        fn $name() {
            sqlite_reruns($command);
        }
    };
}
macro_rules! script {
    ($name:ident, $command:expr) => {
        #[test]
        fn $name() {
            reruns($command);
        }
    };
}

/// A stand-in `node`: `-r DIR` loads `DIR/index.js`, which fails when it calls `process.exit(1)`.
const NODE: &str = r#"#!/bin/sh
while [ $# -gt 0 ]; do
  if [ "$1" = -r ]; then
    if grep -q 'process.exit(1)' "$2/index.js"; then exit 1; fi
    shift
  fi
  shift
done
"#;

/// A stand-in `pnpm`: everything after `exec` runs.
const PNPM: &str = r#"#!/bin/sh
while [ $# -gt 0 ] && [ "$1" != exec ]; do shift; done
shift
exec "$@"
"#;

/// A stand-in `sqlite3` for two of its commands: `.sh CMD` runs CMD, and after `.output '|CMD'`
/// a `select` of quoted strings joined by `||` is piped to CMD.
const SQLITE3: &str = r#"#!/bin/sh
shift
pipe=
for arg in "$@"; do
  case $arg in
    .sh\ *) sh -c "${arg#.sh }" ;;
    .output\ *) pipe=$(printf '%s' "${arg#.output }" | tr -d "'|") ;;
    select\ *)
      text=$(printf '%s' "${arg#select }" | sed "s/' *|| *'//g; s/^'//; s/'$//")
      if [ -n "$pipe" ]; then printf '%s\n' "$text" | $pipe; else printf '%s\n' "$text"; fi ;;
  esac
done
"#;

/// [`reruns`] on a runner whose `sqlite3` is [`SQLITE3`].
fn sqlite_reruns(command: &str) {
    breaking_reruns_with(
        command,
        &[],
        "tools/check.sh",
        BROKEN,
        &[("sqlite3", SQLITE3)],
    );
}

// Controls: spellings #401's own tests cover.
hook!(control_flock_cp, "flock lock.log cp -r hooks/. .git/hooks/");
#[test]
fn control_git_clone_template() {
    breaking_reruns(
        "git clone -q --template=tmpl . cl",
        &[("tmpl/hooks/post-checkout!", POST_CHECKOUT)],
        "tmpl/hooks/post-checkout",
        BROKEN,
    );
}

// A function defined inside a command substitution (a subshell) doesn't shadow the program
// after it.
hook!(
    function_from_substitution_shadows_cp,
    ": $(cp() { :; })\ncp -r hooks/. .git/hooks/"
);

// git reads an abbreviated long option as the whole one.
#[test]
fn git_clone_template_abbreviated() {
    breaking_reruns(
        "git clone -q --templ=tmpl . cl",
        &[("tmpl/hooks/post-checkout!", POST_CHECKOUT)],
        "tmpl/hooks/post-checkout",
        BROKEN,
    );
}
#[test]
fn git_clone_config_abbreviated() {
    breaking_reruns(
        "git clone -q --conf=core.hooksPath=../hooks . cl",
        &[("hooks/post-checkout!", POST_CHECKOUT)],
        "hooks/post-checkout",
        BROKEN,
    );
}
script!(
    git_fetch_upload_pack_abbreviated,
    "git fetch -q --upload-pa=\"sh tools/che''ck.sh >&2 && git-upload-pack\" ."
);

// A quoted program name after a wrapper.
hook!(
    wrapped_quoted_program,
    "flock lock.log \"cp\" -r hooks/. .git/hooks/"
);
// A package manager's global option before `exec` hides the subcommand.
#[test]
fn package_manager_option_before_exec() {
    breaking_reruns_with(
        &format!("pnpm --silent exec cp -r hooks/. .git/hooks/\n{COMMIT}"),
        &[
            ("hooks/pre-commit!", "#!/bin/sh\necho hook ran\n"),
            ("package.json", "{\"name\":\"x\",\"version\":\"1.0.0\"}\n"),
        ],
        "hooks/pre-commit",
        BROKEN,
        &[("pnpm", PNPM)],
    );
}
// Options of tar and git that run a program.
hook!(
    tar_checkpoint_action,
    "tar -cf /dev/null --checkpoint=1 --checkpoint-action=exec='cp -r hooks/. .git/hooks/' src"
);
script!(
    git_rebase_exec,
    "git -c user.email=a@b -c user.name=a rebase -q --root -x \"sh tools/che''ck.sh\""
);
// node's options after `-p`'s expression still load a module.
#[test]
fn node_print_then_require() {
    breaking_reruns_with(
        "node -p 1 -r ./tools",
        &[("tools/index.js", "console.log('index ran')\n")],
        "tools/index.js",
        "process.exit(1)\n",
        &[("node", NODE)],
    );
}

// A wrapper's option that takes a command line, and functions that may not exist.
hook!(
    env_split_string_equals,
    "env --split-string='cp -r hooks/. .git/hooks/'"
);
hook!(
    function_defined_in_untaken_branch,
    "if false; then cp() { :; }; fi\ncp -r hooks/. .git/hooks/"
);
hook!(
    function_defined_in_subshell,
    "(cp() { :; })\ncp -r hooks/. .git/hooks/"
);

// A build tool after a write, behind a wrapper or by its path.
#[test]
fn build_tool_behind_nice_after_write() {
    breaking_reruns(
        "printf 'all: ; sh tools/%s\\n' check.sh > rules.txt\nnice make all",
        &[("Makefile", "include rules.txt\n")],
        "tools/check.sh",
        BROKEN,
    );
}
#[test]
fn build_tool_by_path_after_write() {
    breaking_reruns(
        "printf 'all: ; sh tools/%s\\n' check.sh > rules.txt\n/usr/bin/make all",
        &[("Makefile", "include rules.txt\n")],
        "tools/check.sh",
        BROKEN,
    );
}

// sqlite3 abbreviates dot-commands, and `.output` pipes.
script_sqlite!(
    sqlite_shell_abbreviated,
    "sqlite3 :memory: \".sh sh tools/che''ck.sh || touch FAIL\"\ntest ! -e FAIL"
);
script_sqlite!(
    sqlite_output_pipe,
    "sqlite3 :memory: \".output '|sh'\" \"select 'sh tools/' || 'check.sh || touch FAIL'\"\ntest ! -e FAIL"
);
