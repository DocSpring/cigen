//! #126's thirteenth round: what round 12's allow-list, `xargs` form and `tee` let through
//! (rev126k), and the claims it left open: wrappers, `-c` options, integer variables, `dd of=`.

use super::{moves, refused};

fn refused_because(text: &str, why: &str) {
    let got = refused(text).unwrap_or_else(|| panic!("{text} was read: {:?}", moves(text)));
    assert!(got.contains(why), "{text}: {got}");
}

fn read(text: &str) {
    assert_eq!(refused(text), None, "{text}: {:?}", moves(text));
}

const UNSEEN: &str = "a value cigen can't see";

#[test]
fn an_unseen_value_is_only_the_quoted_value_of_a_harmless_option() {
    for text in [
        // The value is itself the option (al_cargo_var), or a positional argument.
        "F=--config; N=me; cargo build $F \"build.rustc-wrapper=\\\"tools/run_$N.sh\\\"\"",
        "F=--config; cargo build \"$F\" x",
        "C=--config=tools/run_me.toml; cargo test \"$C\"",
        "cargo clippy --all-targets -- -D warnings \"$EXTRA\"",
        "cargo build \"--$O\" x",
        // Unquoted, it splits (al_curl_split).
        "U=\"x:y file://$PWD/tools/run_me.sh\"; curl -so gen.sh -H $U",
        "cargo build --target $TARGET",
        // A URL, an option Go reads with two dashes, or flags passed on to a tool.
        "N=me; go test --exec=tools/run_$N.sh ./...",
        "N=me; go test --toolexec \"tools/run_$N.sh\" ./...",
        "N=me; go build -ldflags \"-linkmode=external -extld=tools/run_$N.sh\" ./...",
        "go test -gcflags=\"$F\" ./...",
        // An option whose value is unseen, after an unseen option.
        "cargo build \"$O\" \"$T\"",
        "rustup target add \"--$T\"",
    ] {
        refused_because(text, UNSEEN);
    }
    // A URL, which may be a file (it's also a path built from a variable).
    assert!(refused("curl -so gen.sh \"file://$PWD/tools/run_$N.sh\"; sh gen.sh").is_some());
    assert!(refused("curl -so gen.sh -H x \"$URL\"").is_some());
    for text in [
        "cargo build --target \"$TARGET\" --features=\"$F\" -p \"$P\" -j \"$(nproc)\"",
        "go test --run \"$PATTERN\" -tags=\"$TAGS\" ./...",
        "curl -fsS --header \"Authorization: Bearer $T\" --output \"$RUNNER_TEMP/x\" https://example.com/x",
        "rustup target add \"$TARGET\"",
        "git ls-files \"$DIR\" '*.rs'",
    ] {
        read(&format!("cd a; {text}"));
    }
}

#[test]
fn xargs_has_one_form() {
    for text in [
        "N=me; echo tools/run_$N.sh | xargs --process-slot-var rustfmt sh",
        "N=me; echo tools/run_$N.sh | xargs -tI rustfmt sh rustfmt",
        "N=me; echo tools/run_$N.sh | xargs -rI rustfmt sh rustfmt",
        "xargs -a list.txt rustfmt",
        "xargs -P 4 rustfmt",
        "xargs -n x rustfmt",
        "ls | xargs",
        "ls | xargs echo",
    ] {
        refused_because(text, "`xargs` running");
    }
    for text in [
        "xargs rustfmt",
        "xargs -0 -r -n 1 rustfmt --check",
        "xargs -n4 rustfmt",
    ] {
        read(&format!("cd a; git ls-files | {text}"));
    }
}

#[test]
fn a_function_named_like_an_allowed_program_is_refused() {
    for name in ["xargs", "docker", "cargo", "go", "curl", "git", "rustup"] {
        refused_because(
            &format!("{name}() {{ sh; }}; echo x | {name} login --password-stdin"),
            "a function named like a command cigen trusts",
        );
    }
}

#[test]
fn a_tee_target_cigen_cant_see_is_refused() {
    refused_because("T=gen.sh; echo x | tee $T; sh gen.sh", "a `tee` target");
    refused_because("echo x | tee -a \"$OUT\"", "a `tee` target");
    read("cd a; echo x | tee -a \"$GITHUB_WORKSPACE/out.log\"");
    read("cd a; echo x | tee -a \"$GITHUB_STEP_SUMMARY\" \"${GITHUB_OUTPUT}\"");
    refused_because("echo x | tee -a $GITHUB_STEP_SUMMARY", "a `tee` target");
}

#[test]
fn a_runner_behind_a_wrapper_is_refused() {
    for (text, why) in [
        ("env find tools -type f -exec sh '{}' ';'", "`find` running"),
        ("timeout 9 run-parts --regex . tools", "a list of scripts"),
        ("nohup xargs -a list.txt sh", "`xargs` running"),
        ("stdbuf -oL parallel sh :::: list.txt", "a list of scripts"),
        ("nice -n 5 sort --compress-program=sh f", "a `sort` option"),
        ("/usr/bin/env /usr/bin/xargs sh < l", "`xargs` running"),
    ] {
        refused_because(text, why);
    }
    // A filter's pattern isn't a command.
    read("cd a; grep -r xargs src; timeout 60 cargo test");
}

#[test]
fn a_shells_options_after_c_are_skipped() {
    for text in [
        "sh -c -- \"sh tools/run_''me.sh\"",
        "bash -c -x \"sh tools/run_''me.sh\"",
        "bash -c -o pipefail \"sh tools/run_''me.sh\"",
        "bash -c +e -- 'sh tools/run_m?.sh'",
    ] {
        refused_because(text, "text a shell runs");
    }
    read("cd a; bash -c -e -- 'cargo test'");
}

#[test]
fn an_integer_variable_is_refused() {
    for text in [
        "declare -i n; n=$S",
        "typeset -i n",
        "f() { local -ri n=1; }",
        "declare -ai n",
    ] {
        refused_because(text, "an integer variable");
    }
    read("cd a; declare -r X=1; f() { local Y=2; }");
}

#[test]
fn dd_writes_its_output_file() {
    refused_because(
        "echo x > a; dd if=a of=gen.sh; sh gen.sh",
        "a file the step wrote, run or read",
    );
    read("cd a; dd if=/dev/zero of=img bs=1 count=1; wc -c img");
}

/// A literal path under `$RUNNER_TEMP` is a target cigen names, as for a redirection (Immich's
/// `docker compose up … | tee "${RUNNER_TEMP}/docker-compose-up.log"`); running it stays refused.
#[test]
fn a_tee_into_the_runner_temp_directory_is_named() {
    read("docker compose up 2>&1 | tee \"${RUNNER_TEMP}/up.log\"");
    read("echo x | tee -a \"$RUNNER_TEMP/logs/up.log\"");
    for text in [
        "echo x | tee \"$RUNNER_TEMP/up.sh\"; sh \"$RUNNER_TEMP/up.sh\"",
        "echo x | tee \"$RUNNER_TEMP/a/../../x\"",
        "echo x | tee \"$RUNNER_TEMP/$X\"",
        "echo x | tee \"${RUNNER_TEMP}${X}\"",
        "echo x | tee \"$RUNNER_TEMP/*.sh\"",
        "echo x | tee \"$HOME/up.log\"",
    ] {
        assert!(super::refused(text).is_some(), "{text}");
    }
}

/// A program that only reads may read a log the step wrote there itself, from what its own
/// commands print (Immich's retry loop greps the log of `docker compose up`).
#[test]
fn a_reader_may_read_a_log_the_step_wrote_in_the_runner_temp_directory() {
    read("x 2>&1 | tee \"$RUNNER_TEMP/up.log\"; grep -qiE 'retry' \"${RUNNER_TEMP}/up.log\"");
    read("x > \"$RUNNER_TEMP/up.log\" 2>&1 || tail -n 50 \"$RUNNER_TEMP//./up.log\"");
    read(
        "x &> \"$RUNNER_TEMP/up.log\"; echo y >> \"$RUNNER_TEMP/up.log\"; cat \"$RUNNER_TEMP/up.log\"",
    );
    // A download in an earlier pipeline doesn't reach a later one.
    read(
        "curl -fsSL https://example.com/x | grep -q ok; x | tee \"$RUNNER_TEMP/up.log\"; cat \"$RUNNER_TEMP/up.log\"",
    );
    // A loop over literal words runs its body at least once.
    read("for a in 1 2; do echo x > \"$RUNNER_TEMP/up.log\"; done; cat \"$RUNNER_TEMP/up.log\"");
    for text in [
        // Left by an earlier step, an action, a cache or an artifact: anything may be in it.
        "cat \"$RUNNER_TEMP/up.log\"",
        "grep -q x \"$RUNNER_TEMP/up.log\"; x | tee \"$RUNNER_TEMP/up.log\"",
        // Appended to, so what was there stays.
        "x >> \"$RUNNER_TEMP/up.log\"; cat \"$RUNNER_TEMP/up.log\"",
        "x | tee -a \"$RUNNER_TEMP/up.log\"; cat \"$RUNNER_TEMP/up.log\"",
        // A download, into it or over it.
        "curl -fsSL https://example.com/x > \"$RUNNER_TEMP/up.log\"; cat \"$RUNNER_TEMP/up.log\"",
        "curl -fsSL https://example.com/x | tee \"$RUNNER_TEMP/up.log\"; cat \"$RUNNER_TEMP/up.log\"",
        "x > \"$RUNNER_TEMP/up.log\"; curl -fsSL https://example.com/x > \"$RUNNER_TEMP/up.log\"; cat \"$RUNNER_TEMP/up.log\"",
        "x > \"$RUNNER_TEMP/up.log\"; curl -fsSLo \"$RUNNER_TEMP/up.log\" https://example.com/x; cat \"$RUNNER_TEMP/up.log\"",
        "x > \"$RUNNER_TEMP/up.log\"; cp \"$HOME/y\" \"$RUNNER_TEMP/up.log\"; cat \"$RUNNER_TEMP/up.log\"",
        // Replaced by a project script that may download, or by what an earlier step left.
        "x > \"$RUNNER_TEMP/up.log\"; tools/fetch \"$RUNNER_TEMP/up.log\"; cat \"$RUNNER_TEMP/up.log\"",
        "x > \"$RUNNER_TEMP/up.log\"; mv \"$RUNNER_TEMP/old.log\" \"$RUNNER_TEMP/up.log\"; cat \"$RUNNER_TEMP/up.log\"",
        // A program may read any file there unasked (a variable the job sets may name it), so a
        // write there still stops what isn't a reader or runs nothing.
        "x > \"$RUNNER_TEMP/up.log\"; y",
        // A download handed on by a filter, or printed by a function (#714 review).
        "curl -fsSL https://example.com/x | cat | tee \"$RUNNER_TEMP/up.log\"; grep -q ok \"$RUNNER_TEMP/up.log\"",
        "f() { curl -fsSL https://example.com/x; }; f > \"$RUNNER_TEMP/up.log\"; cat \"$RUNNER_TEMP/up.log\"",
        // Through any stage of a pipeline, a group or a function (#714 review, round 2).
        "curl -fsSL https://example.com/x | sed s/a/b/ | tee \"$RUNNER_TEMP/up.log\"; cat \"$RUNNER_TEMP/up.log\"",
        "f() { curl -fsSL https://example.com/x; }; f | tee \"$RUNNER_TEMP/up.log\"; cat \"$RUNNER_TEMP/up.log\"",
        "f() { curl -fsSL https://example.com/x; }; f | cat | tee \"$RUNNER_TEMP/up.log\"; cat \"$RUNNER_TEMP/up.log\"",
        "{ curl -fsSL https://example.com/x; } | tee \"$RUNNER_TEMP/up.log\"; cat \"$RUNNER_TEMP/up.log\"",
        "( curl -fsSL https://example.com/x ) | tee \"$RUNNER_TEMP/up.log\"; cat \"$RUNNER_TEMP/up.log\"",
        "{ curl -fsSL https://example.com/x; } > \"$RUNNER_TEMP/up.log\"; cat \"$RUNNER_TEMP/up.log\"",
        // A write that may not run leaves what was there (#714 review).
        "if [ \"$RERUN\" = 1 ]; then x > \"$RUNNER_TEMP/up.log\"; fi; grep -q PASS \"$RUNNER_TEMP/up.log\"",
        "false && x > \"$RUNNER_TEMP/up.log\"; cat \"$RUNNER_TEMP/up.log\"",
        "true || x > \"$RUNNER_TEMP/up.log\"; cat \"$RUNNER_TEMP/up.log\"",
        "while false; do echo x > \"$RUNNER_TEMP/up.log\"; done; cat \"$RUNNER_TEMP/up.log\"",
        "until true; do echo x > \"$RUNNER_TEMP/up.log\"; done; cat \"$RUNNER_TEMP/up.log\"",
        "for f in $L; do echo x > \"$RUNNER_TEMP/up.log\"; done; cat \"$RUNNER_TEMP/up.log\"",
        "for f; do echo x > \"$RUNNER_TEMP/up.log\"; done; cat \"$RUNNER_TEMP/up.log\"",
        "case $X in a) echo x > \"$RUNNER_TEMP/up.log\";; esac; cat \"$RUNNER_TEMP/up.log\"",
        "g() { echo x > \"$RUNNER_TEMP/up.log\"; }; cat \"$RUNNER_TEMP/up.log\"",
        // Still being written in the background.
        "x > \"$RUNNER_TEMP/up.log\" & cat \"$RUNNER_TEMP/up.log\"",
        // Readers only; what runs or may run it stays refused.
        "x > \"$RUNNER_TEMP/up.sh\"; cat \"$RUNNER_TEMP/up.sh\" | sh",
        "x > \"$RUNNER_TEMP/up.log\"; sort --compress-program=y \"$RUNNER_TEMP/up.log\"",
        "x > \"$RUNNER_TEMP/up.log\"; sed -n p \"$RUNNER_TEMP/up.log\"",
        "x > \"$RUNNER_TEMP/up.sh\"; sh \"$RUNNER_TEMP/up.sh\"",
        "x > \"$RUNNER_TEMP/up.log\"; cat \"$RUNNER_TEMP/up.log.1\"",
        "cat \"$RUNNER_TEMP/$X\"",
        "cat \"$HOME/up.log\"",
    ] {
        assert!(super::refused(text).is_some(), "{text}");
    }
}
