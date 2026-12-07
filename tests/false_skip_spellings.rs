//! The third review of #293 found the write rules matched a command's name and its options'
//! places literally, so other spellings of the same routes still skipped. Each test here runs
//! the job, breaks the file the step reaches without naming it, and asserts the next run does
//! the work again and fails: a filter that writes a file itself, a writer or git behind a path
//! or a wrapper, a combined in-place option, a git option that hides the ones after it, git's
//! directory by another variable, `-Mlib=` for `-I`, and a write in text a shell or an
//! interpreter runs. The controls at the end keep skipping.

mod support;

use support::breaking::{
    BROKEN, COMMIT, always_runs_warning, breaking_reruns, hook_reruns, reruns,
};

/// `sort -o` and `uniq IN OUT` write a file with no redirection.
#[test]
fn a_filter_that_writes_a_file() {
    reruns("printf 'sh tools/%s\\n' check.sh | sort -o gen.sh\nsh gen.sh");
    reruns("printf 'all:\\n\\tsh tools/%s\\n' check.sh | uniq - Makefile\nmake all");
    reruns("printf 'sh tools/%s\\n' check.sh > gen.txt\nsort -o gen.sh gen.txt\nsh gen.sh");
    reruns("printf 'sh tools/%s\\n' check.sh > gen.txt\nsort --output=gen.sh gen.txt\nsh gen.sh");
}

/// `>& file` writes the file (only `>&2` and its kin name a descriptor), and `/dev/shm` holds
/// files, unlike `/dev/null`.
#[test]
fn a_redirection_that_looks_like_a_descriptor_or_a_device() {
    reruns("out=$(printf 'sh tools/%s\\n' check.sh >& gen.sh)\nsh gen.sh");
    #[cfg(target_os = "linux")]
    reruns("printf 'sh tools/%s\\n' check.sh > /dev/shm/cigen-gen.sh\nsh /dev/shm/cigen-gen.sh");
}

/// A writer or git named by its path, or run by a wrapper.
#[test]
fn a_writer_behind_a_path_or_a_wrapper() {
    for copy in [
        "/bin/cp -r hooks/. .git/hooks/",
        "env cp -r hooks/. .git/hooks/",
        "env LC_ALL=C cp -r hooks/. .git/hooks/",
        "command cp -r hooks/. .git/hooks/",
        "nice -n 5 cp -r hooks/. .git/hooks/",
        "timeout -k 1 30 cp -r hooks/. .git/hooks/",
        "nohup env /bin/cp -r hooks/. .git/hooks/",
        "/usr/bin/git config core.hooksPath hooks",
        "env git config core.hooksPath hooks",
    ] {
        hook_reruns(&format!("{copy}\n{COMMIT}"));
    }
    hook_reruns(&format!("env git -c core.hooksPath=hooks {}", &COMMIT[4..]));
}

/// `-Ei` edits in place as `-i` does.
#[test]
fn an_in_place_edit_in_a_combined_option() {
    hook_reruns(&format!(
        "sed -Ei '/^.core./a hooksPath = hooks' .git/config\n{COMMIT}"
    ));
}

/// A git option that takes a value hid the `-c` or `config` after it.
#[test]
fn a_git_option_before_the_subcommand() {
    hook_reruns(&format!(
        "git --namespace x -c core.hooksPath=hooks {}",
        &COMMIT[4..]
    ));
    hook_reruns(&format!(
        "git --namespace x config core.hooksPath hooks\n{COMMIT}"
    ));
    breaking_reruns(
        "git --exec-path=tools/gitbin hello",
        &[("tools/gitbin/git-hello!", "#!/bin/sh\necho hello\n")],
        "tools/gitbin/git-hello",
        BROKEN,
    );
}

const GIT_DIRECTORY: &[(&str, &str)] = &[
    ("gd/HEAD", "ref: refs/heads/main\n"),
    ("gd/objects/.keep", ""),
    ("gd/refs/.keep", ""),
    ("gd/config", "[alias]\n\tcheck = !echo fine\n"),
];

/// A committed directory git reads as its own, with an alias in its config.
#[test]
fn a_committed_git_directory() {
    for command in ["git --git-dir=gd check", "GIT_COMMON_DIR=gd git check"] {
        breaking_reruns(
            command,
            GIT_DIRECTORY,
            "gd/config",
            "[alias]\n\tcheck = !exit 1\n",
        );
    }
}

/// `-Mlib=tools` is `-Itools` by another name.
#[test]
fn a_perl_library_directory_by_another_name() {
    breaking_reruns(
        "PERL5OPT=\"-Mlib=tools -Mrun_me\" perl -e 1",
        &[("tools/run_me.pm", "1;\n")],
        "tools/run_me.pm",
        "die 'broken';\n",
    );
}

/// A write in the text a shell runs, or made by an inline program.
#[test]
fn a_write_in_text_another_program_runs() {
    // The text holds no quote, so what it writes runs the script by its path.
    breaking_reruns(
        "sh -c 'printf %s%s tools/chec k.sh > gen.sh'\nsh gen.sh",
        &[("tools/check.sh!", "#!/bin/sh\necho checked\n")],
        "tools/check.sh",
        BROKEN,
    );
    reruns("bash -c 'cp tools/check.sh gen.sh'\nsh gen.sh");
    reruns("awk 'BEGIN{print \"sh tools/chec\" \"k.sh\" > \"gen.sh\"}'\nsh gen.sh");
    reruns("python3 -c 'open(\"gen.sh\", \"w\").write(\"sh tools/chec\" + \"k.sh\")'\nsh gen.sh");
    reruns("perl -e 'open(F, \">gen.sh\"); print F \"sh tools/chec\" . \"k.sh\"'\nsh gen.sh");
}

/// A write made inside a command substitution.
#[test]
fn a_write_in_a_command_substitution() {
    reruns("out=$(printf 'sh tools/%s\\n' check.sh | tee gen.sh)\nsh gen.sh");
    reruns("out=$(cp tools/check.sh gen.sh)\nsh gen.sh");
    reruns("echo \"`cp tools/check.sh gen.sh`\"\nsh gen.sh");
    hook_reruns(&format!("out=$(cp -r hooks/. .git/hooks/)\n{COMMIT}"));
}

/// What steps commonly do keeps the job skipping.
#[test]
fn common_spellings_still_skip() {
    for command in [
        "git config --global --add safe.directory \"$GITHUB_WORKSPACE\"\nsh tools/check.sh",
        "git config --global core.autocrlf false\nsh tools/check.sh",
        "git config core.longpaths true\nsh tools/check.sh",
        "git --no-pager log -1 --oneline\nsh tools/check.sh",
        "sleep 30 &\nsh tools/check.sh 2>&1 | tee server.log",
        "echo started > run.log\necho \"$(date)\"\nsh tools/check.sh",
        "sudo apt-get install -y jq\nsh tools/check.sh",
        "env CI=1 sh tools/check.sh",
        "sort names.txt | uniq -c\nsh tools/check.sh",
    ] {
        assert_eq!(always_runs_warning(command), None, "{command}");
    }
}
