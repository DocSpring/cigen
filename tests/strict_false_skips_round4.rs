//! The fourth review of #293 (#347): spellings of a write the reader missed, each run end to end
//! in mockci. Each job reaches a committed file no command names; the second commit makes that
//! file fail and touches no declared input, and the job must run again and fail.

mod support;

use support::breaking::{BROKEN, COMMIT, breaking_reruns, hook_reruns, reruns};

const POST_CHECKOUT: &str = "#!/bin/sh\necho hook ran\n";

macro_rules! hook {
    ($name:ident, $command:expr) => {
        #[test]
        fn $name() {
            hook_reruns(&format!("{}\n{COMMIT}", $command));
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

// Controls: the spellings the PR's own tests cover must rerun.
hook!(control_substitution, ": $(cp -r hooks/. .git/hooks/)");
hook!(control_sh_c, "sh -c \"cp -r hooks/. .git/hooks/\"");

// A writer inside a command substitution.
hook!(
    subst_in_for_words,
    "for f in $(cp -r hooks/. .git/hooks/); do echo $f; done"
);
hook!(
    subst_in_case_word,
    "case \"$(cp -r hooks/. .git/hooks/)\" in *) echo ok;; esac"
);
hook!(subst_backslash_name, ": $(\\cp -r hooks/. .git/hooks/)");
hook!(subst_quoted_name, ": $(c\"p\" -r hooks/. .git/hooks/)");
hook!(
    subst_leading_redirect,
    ": $(</dev/null cp -r hooks/. .git/hooks/)"
);
hook!(
    subst_function_keyword,
    ": $(function f { cp -r hooks/. .git/hooks/; }; f)"
);
hook!(
    subst_xargs,
    ": $(echo hooks/. | xargs -I% cp -r % .git/hooks/)"
);
hook!(
    subst_git_config_leading_redirect,
    ": $(2>/dev/null git config core.hooksPath hooks)"
);

// A writer in the text of `sh -c`.
hook!(
    sh_c_leading_redirect,
    "sh -c \"</dev/null cp -r hooks/. .git/hooks/\""
);
hook!(
    sh_c_xargs,
    "sh -c \"echo hooks/. | xargs -I% cp -r % .git/hooks/\""
);
hook!(
    sh_c_builtin_command,
    "bash -c \"builtin command cp -r hooks/. .git/hooks/\""
);
hook!(
    sh_c_git_config_xargs,
    "sh -c \"echo hooks | xargs git config core.hooksPath\""
);

// A wrapper the list doesn't hold, and a program that takes shell text.
hook!(wrapper_flock, "flock lock.log cp -r hooks/. .git/hooks/");
hook!(wrapper_taskset, "taskset -c 0 cp -r hooks/. .git/hooks/");
hook!(wrapper_chrt, "chrt -o 0 cp -r hooks/. .git/hooks/");
hook!(
    wrapper_flock_git_config,
    "flock lock.log git config core.hooksPath hooks"
);
hook!(
    text_flock_c,
    "flock lock.log -c \"cp -r hooks/. .git/hooks/\""
);
hook!(
    text_script_c,
    "script -qec \"cp -r hooks/. .git/hooks/\" /dev/null"
);

#[test]
fn wrapper_flock_git_c() {
    hook_reruns(&format!(
        "flock lock.log git -c core.hooksPath=hooks {}",
        &COMMIT[4..]
    ));
}

// git clone's own settings.
#[test]
fn git_clone_c_hooks_path() {
    breaking_reruns(
        "git clone -q -c core.hooksPath=../hooks . cl",
        &[("hooks/post-checkout!", POST_CHECKOUT)],
        "hooks/post-checkout",
        BROKEN,
    );
}
#[test]
fn git_clone_template() {
    breaking_reruns(
        "git clone -q --template=tmpl . cl",
        &[("tmpl/hooks/post-checkout!", POST_CHECKOUT)],
        "tmpl/hooks/post-checkout",
        BROKEN,
    );
}

// A write the allow-list takes for a log, then read by a program.
script!(
    log_named_joined_to_an_option,
    "printf 'all: ; sh tools/%s\\n' check.sh > rules.txt\nmake -frules.txt all"
);
script!(
    log_named_joined_dot_log,
    "printf 'all: ; sh tools/%s\\n' check.sh > build.log\nmake -fbuild.log all"
);
#[test]
fn log_included_by_a_committed_makefile() {
    breaking_reruns(
        "printf 'all: ; sh tools/%s\\n' check.sh > rules.txt\nmake all",
        &[("Makefile", "include rules.txt\n")],
        "tools/check.sh",
        BROKEN,
    );
}

// Writers the list doesn't hold (STATUS 52 says a program cigen doesn't know as a writer is open).
const MK: (&str, &str) = ("tools/mk.txt", "all: ; sh tools/check.sh\n");
#[test]
fn writer_shuf_o() {
    breaking_reruns(
        "shuf tools/mk.txt -o Makefile\nmake all",
        &[MK],
        "tools/check.sh",
        BROKEN,
    );
}
#[test]
fn writer_link() {
    breaking_reruns(
        "link tools/mk.txt Makefile\nmake all",
        &[MK],
        "tools/check.sh",
        BROKEN,
    );
}
#[test]
fn writer_iconv_o() {
    breaking_reruns(
        "iconv -f utf-8 -t utf-8 -o Makefile tools/mk.txt\nmake all",
        &[MK],
        "tools/check.sh",
        BROKEN,
    );
}
script!(
    writer_find_fprintf,
    "find tools -name check.sh -fprintf Makefile 'all: ; sh %p\\n'\nmake all"
);
// Control for the two above: cp is a known writer.
#[test]
fn control_cp_then_make() {
    breaking_reruns(
        "cp tools/mk.txt Makefile\nmake all",
        &[MK],
        "tools/check.sh",
        BROKEN,
    );
}

// An inline program that runs a script (STATUS 52 lists this as open).
script!(
    inline_python_runs,
    "python3 -c \"import os, sys; sys.exit(os.system('sh tools/' + 'check.sh') >> 8)\""
);
script!(
    inline_awk_runs,
    "awk 'BEGIN { exit system(\"sh tools/\" \"check.sh\") }'"
);

// Late additions: a write to /dev/shm counts as a write to a device, and `>&` to a file in shell
// text counts as a descriptor.
script!(
    dev_shm_script,
    "printf 'sh tools/%s\\n' check.sh > /dev/shm/rev293-e2e.sh\nsh /dev/shm/rev293-e2e.sh"
);
script!(
    dev_shm_make_f,
    "printf 'all: ; sh tools/%s\\n' check.sh > /dev/shm/rev293-e2e.mk\nmake -f /dev/shm/rev293-e2e.mk all"
);
#[test]
fn shell_text_redirect_gt_amp() {
    breaking_reruns(
        "bash -c \"cat tools/mk.txt >& Makefile\"\nmake all",
        &[MK],
        "tools/check.sh",
        BROKEN,
    );
}
#[test]
fn substitution_redirect_gt_amp() {
    breaking_reruns(
        ": $(cat tools/mk.txt >& Makefile)\nmake all",
        &[MK],
        "tools/check.sh",
        BROKEN,
    );
}
