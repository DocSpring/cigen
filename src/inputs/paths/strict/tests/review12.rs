//! #126's twelfth review: `PATH`, options that run a program, functions named like trusted
//! commands, arithmetic on a value cigen can't see, runners fed a list, files a step writes and
//! runs, and text a shell runs with `-c`; and the common steps it lets skip again.

use super::{moves, refused};

fn refused_because(text: &str, why: &str) {
    let got = refused(text).unwrap_or_else(|| panic!("{text} was read: {:?}", moves(text)));
    assert!(got.contains(why), "{text}: {got}");
}

fn read(text: &str) {
    assert_eq!(refused(text), None, "{text}: {:?}", moves(text));
}

#[test]
fn a_change_to_path_naming_the_project_is_refused() {
    for text in [
        "PATH=\"$PWD/tools:$PATH\" run_me.sh",
        "PATH=tools:$PATH; run_me.sh",
        "export PATH=\"$GITHUB_WORKSPACE/tools:$PATH\"",
        "printf -v PATH %s x",
        "declare PATH",
        "read PATH",
        "declare -n p=PATH",
    ] {
        refused_because(text, "a change to `PATH`");
    }
    refused_because(
        "echo \"$GITHUB_WORKSPACE/tools\" >> \"$GITHUB_PATH\"",
        "`$GITHUB_PATH`",
    );
    refused_because("echo tools >> \"$GITHUB_PATH\"", "`$GITHUB_PATH`");
    read("cd a; PATH=\"$HOME/.cargo/bin:$PATH\"; cargo build");
    read("cd a; PATH=/usr/local/go/bin:$PATH go version");
    read("cd a; echo \"$HOME/.local/bin\" >> \"$GITHUB_PATH\"");
    read("cd a; echo \"$RUNNER_TEMP/bin\" >> $GITHUB_PATH");
}

#[test]
fn options_and_runners_that_run_a_program_are_refused() {
    for (text, why) in [
        (
            "printf x | sort -S 1K --compress-program=sh",
            "a `sort` option",
        ),
        ("printf x | sort --co sh", "a `sort` option"),
        ("find tools -type f -exec sh '{}' ';'", "`find` running"),
        ("find tools -execdir sh '{}' +", "`find` running"),
        ("find tools -ok sh '{}' ';'", "`find` running"),
        ("run-parts tools", "a list of scripts"),
        ("parallel sh :::: list.txt", "a list of scripts"),
        ("xargs -a list.txt sh", "`xargs` running"),
        ("xargs --arg-file list.txt sh", "`xargs` running"),
        ("xargs -n1 sh < list.txt", "`xargs` running"),
        ("git ls-files | xargs -I F sh F", "`xargs` running"),
    ] {
        refused_because(text, why);
    }
    read("cd a; git ls-files | sort -u | sort -r");
    read("cd a; find src -type f -print");
    read("cd a; git ls-files '*.rs' | xargs rustfmt --check");
    read("cd a; git ls-files -z | xargs -0 -r -n 1 rustfmt");
}

#[test]
fn a_function_named_like_a_trusted_command_is_refused() {
    for name in ["cat", "grep", "echo", "tee", "test", "rm", "sort"] {
        refused_because(
            &format!("{name}() {{ xargs sh; }}; echo x | {name}"),
            "a function named like a command cigen trusts",
        );
    }
    read("cd a; build() { cargo build; }; build");
}

#[test]
fn arithmetic_on_a_value_cigen_cant_see_is_refused() {
    for text in [
        "[[ $S -eq 0 ]]",
        "[[ 1 -lt \"$S\" ]]",
        "[[ -v $S ]]",
        "test -v \"$S\"",
        "[ -v \"$S\" ]",
        "printf -v \"$S\" x",
        "printf -vX \"$S\"",
    ] {
        refused_because(text, "arithmetic on a value");
    }
    read("cd a; [[ \"$S\" == x ]] && echo y");
    read("cd a; test -n \"$S\"; [ \"$S\" -eq 1 ] || printf '%s' \"$S\"");
}

#[test]
fn a_file_the_step_wrote_is_not_run() {
    // A script run by the name the step wrote it as says so, whatever else refuses it (#626).
    for text in [
        "printf 'sh tools/%s.sh' run_me > gen.sh; sh gen.sh",
        "echo \"sh tools/$S.sh\" > gen.sh; bash ./gen.sh",
        "echo x | tee gen.sh; sh gen.sh",
        "echo x | tee -a l; cat < l; sh l",
        "echo x > gen.sh; chmod +x gen.sh; ./gen.sh",
    ] {
        refused_because(text, "a file the step wrote, run or read");
    }
    for text in [
        "echo x > l; bash < l",
        "{ echo x; } > l; while read f; do echo \"$f\"; done < l",
        "echo x > gen.sh; sh -c 'sh gen.sh'",
    ] {
        refused_because(text, "a write to a file a program may read");
    }
    read("cd a; cargo test > test.log 2>&1; grep -c ok test.log; cat test.log | head -5");
    read("cd a; echo x > out.txt; rm out.txt; cargo build");
}

#[test]
fn text_a_shell_runs_must_be_plain_words() {
    for text in [
        "bash -c \"sh tools/run_\\\"\\\"me.sh\"",
        "sh -c \"sh tools/run_''me.sh\"",
        "sh -c 'sh tools/run_\\me.sh'",
        "bash -c 'sh tools/run_me{,}.sh'",
        "bash -c 'sh tools/run_m?.sh'",
        "timeout 5 bash -ec 'sh tools/run_m*.sh'",
        "env /bin/sh -c 'sh tools/[r]un_me.sh'",
    ] {
        refused_because(text, "text a shell runs");
    }
    read("cd a; bash -c 'cargo test && cargo build'");
    read("cd a; sh -ec 'sh tools/run_me.sh'");
    // Inline interpreter code is the documented gap (STATUS's known problems).
    read("cd a; python3 -c 'print(1)'");
}

#[test]
fn programs_whose_arguments_never_name_a_script_take_a_value() {
    for text in [
        "cargo build --release --target \"$TARGET\"",
        "cargo test --features \"$FEATURES\"",
        "cargo build -j \"$(nproc)\"",
        "rustup target add \"$TARGET\"",
        "rustup component add \"$C\"",
        "go test ./... -run \"$PATTERN\"",
        "go build -o \"$OUT\" ./cmd/x",
        "curl -fsSL -H \"Authorization: Bearer $TOKEN\" https://example.com/x -o x",
        "curl -o \"$RUNNER_TEMP/x\" https://example.com/x",
        "echo \"$TOKEN\" | docker login ghcr.io -u \"$USER\" --password-stdin",
        "git ls-files \"$DIR\"",
        "cargo test 2>&1 | tee -a \"$GITHUB_STEP_SUMMARY\"",
        // #552: a tag or a build argument's value names no file.
        "docker build -t \"img:$GITHUB_SHA\" .",
        "docker build --build-arg A=\"$X\" .",
        "docker build --tag=\"img:$V\" --label \"sha=$GITHUB_SHA\" .",
        "docker buildx build --platform \"$PLATFORMS\" -t \"$T\" --push .",
        "podman image build -t \"$T\" .",
    ] {
        read(&format!("cd a; {text}"));
    }
    for text in [
        "cargo run --bin $B",
        "cargo $SUB",
        "cargo build --manifest-path $X",
        "cargo build --manifest-path=$X",
        "cargo --config \"$C\" build",
        "cargo test --config $C",
        "cargo +nightly build --target $T",
        "go run $F",
        "go test -exec \"$X\" ./...",
        "go build -toolexec=$X ./...",
        "go test -C $D ./...",
        "rustup run $T cargo build",
        "curl -K \"$CONFIG\" https://example.com/x",
        "curl \"$URL\"",
        "docker login -p \"$P\" ghcr.io",
        "echo x | docker login -p \"$P\" --password-stdin ghcr.io",
        // `docker run "$IMAGE"`: its image is read by the docker walk, which refuses one it can't
        // see (#933, `tests/docker_run_after_build.rs`).
        "docker run \"$CONTEXT\" \"$IMAGE\"",
        "docker build \"$CONTEXT\"",
        "docker build -f \"$DOCKERFILE\" .",
        "docker build --build-context base=\"$D\" .",
        "docker build --secret id=x,src=\"$F\" .",
        "docker build -t $TAG .",
        "docker $SUB -t x .",
        "podman() { sh \"$1\"; }; podman build -t \"$T\" .",
        "git -C \"$D\" ls-files",
        "git ls-files --exclude-from=$F",
        "make -j$(nproc --help)",
    ] {
        assert!(
            refused(&format!("cd a; {text}")).is_some(),
            "{text} was read"
        );
    }
}
