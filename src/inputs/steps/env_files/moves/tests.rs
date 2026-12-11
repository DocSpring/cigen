use super::moves;

fn found(text: &str) -> Vec<String> {
    moves(text, false, false).unwrap_or_else(|| panic!("a computed move in {text}"))
}

#[test]
fn finds_each_spelling_of_a_move() {
    assert_eq!(
        found("cd sub; sh ../tools/b.sh && make -C lib --directory=x -Cy"),
        ["sub", "lib", "x", "y"]
    );
    assert_eq!(found(r#"{"s": "cd pkg && sh ../tools/n.sh"}"#), ["pkg"]);
    assert_eq!(found("npm --prefix web run a"), ["web"]);
    assert_eq!(
        found("cd -P a; cd -- b; cd -L -e c; pushd -n d"),
        ["a", "b", "c", "d"]
    );
    assert_eq!(found("cd \"su\"b"), ["sub"]);
    assert!(found("cd").is_empty());
    assert!(found("cd -").is_empty());
}

/// Each runner the review found (#556 round 6): a literal value moves for any program.
#[test]
fn a_literal_option_moves_for_any_program() {
    for (text, dir) in [
        ("mise -C sub exec -- sh ../tools/b.sh", "sub"),
        ("mise --cd sub exec -- sh ../tools/b.sh", "sub"),
        ("uv --directory sub run sh ../tools/b.sh", "sub"),
        ("uv run --directory sub sh ../tools/b.sh", "sub"),
        ("uv run --directory=sub sh ../tools/b.sh", "sub"),
        ("poetry -C sub run sh ../tools/b.sh", "sub"),
        ("poetry --directory sub run sh ../tools/b.sh", "sub"),
        ("npx --prefix sub sh ../tools/b.sh", "sub"),
        ("env --chdir=sub sh ../tools/b.sh", "sub"),
        ("env --chdir sub sh ../tools/b.sh", "sub"),
        ("sudo -D sub sh ../tools/b.sh", "sub"),
        ("deno task --cwd sub b", "sub"),
        ("corepack pnpm -C sub exec sh ../tools/b.sh", "sub"),
        ("tar -xzf a.tgz -C out", "out"),
    ] {
        assert_eq!(found(text), [dir], "{text}");
    }
    // `-D` is a directory only to sudo.
    assert!(found("cmake -D X=1 .").is_empty());
}

#[test]
fn a_computed_option_refuses() {
    for text in [
        "$(PROMU) build --prefix $(PREFIX)",
        "make -C $(SUB)",
        "uv --directory \"$D\" run x",
        "env --chdir=$D sh b.sh",
        "sudo -D \"$D\" sh b.sh",
    ] {
        assert_eq!(moves(text, false, false), None, "{text}");
    }
}

#[test]
fn where_the_command_runs_is_here() {
    assert_eq!(
        moves("\"lint\": \"cd $INIT_CWD && eslint\"", true, false),
        Some(vec![".".to_string()])
    );
    assert_eq!(found("cd \"$PWD/sub\""), ["./sub"]);
    assert_eq!(found("cd ${PWD}/a; cd $(CURDIR)/b"), ["./a", "./b"]);
    assert_eq!(moves("cd \"$PWD_OLD/sub\"", false, false), None);
}

/// Every variable is computed, however the text assigns it: its value may come from the job's
/// environment, a sourced file, `read`, a loop or make's command line (#556 round 6).
#[test]
fn a_computed_move_is_none() {
    for text in [
        "cd \"$D\"",
        "D=sub; cd \"$D\"",
        "[ -n \"$D\" ] || D=sub\ncd \"$D\"",
        "for D in other; do cd \"$D\"; done",
        "UI_PATH = web/ui\nt:\n\tcd $(UI_PATH) && pnpm i",
        "D ?= sub\nall:\n\tcd $(D) && sh ../tools/b.sh",
        "cd \"$(git rev-parse --show-toplevel)/sub\"",
        "cd \"$OLDPWD\"/sub",
        "cd `pwd`/sub",
        "pushd \"$DIR\"",
        "cd -P \"$D\"",
    ] {
        assert_eq!(moves(text, false, false), None, "{text}");
    }
}

/// #556 round 7: a computed option value refuses for any program (round 10: none is exempt), and
/// `$PWD` and `$INIT_CWD` are trusted only where they hold where the command runs.
#[test]
fn a_computed_value_refuses_off_the_list_and_here_only_in_context() {
    for text in [
        "start-stop-daemon --start --chdir \"$D\" --startas /bin/sh -- ../tools/b.sh",
        "\"lint\": \"cd $INIT_CWD/sub && make s\"",
        "PWD=other; cd \"$PWD\"",
        "export INIT_CWD=other\ncd $INIT_CWD",
        "cd ~/work/r/r/sub && make s",
        "cd ~",
        "$(MAKE) -C $(SUB) s",
        "gem build -C \"$D\" a.gemspec",
        // A wrapper's own option before the program it runs.
        "env -C \"$D\" tar -xf a.tar",
        "sudo -D \"$D\" tar -xf a.tar",
        "npm install --prefix \"$D\"",
        "npm install --global --cwd \"$D\" x",
        "cmake -E chdir \"$D\" make",
        "cmake --install . --prefix \"$P\"",
        "start-stop-daemon --chdir \"$D\" --name install --exec /bin/sh",
        "FOO=1 sudo -u ci start-stop-daemon --chdir \"$D\" --name tar",
        // No program's own option is exempt (round 10), but an extractor's destination.
        "$(PROMU) build --prefix $(PREFIX)",
        "timeout -s KILL 5m nice -n 5 rsync -a --chdir=\"$D\" a b",
    ] {
        assert_eq!(moves(text, false, false), None, "{text}");
    }
    assert_eq!(
        moves("export INIT_CWD=other\ncd $INIT_CWD", true, false),
        None
    );
    for text in [
        "npm install --global --prefix \"$RUNNER_TEMP/corepack\" corepack",
        "yarn global add x --prefix=\"$P\"",
    ] {
        assert_eq!(moves(text, false, false), Some(Vec::new()), "{text}");
    }
    assert_eq!(
        moves("cmake -E chdir sub make", false, false),
        Some(vec!["sub".to_string()])
    );
    // A lone closing backquote ends a substitution; one that opens one is computed.
    let prose = "running `gem install idn -- --with-dir=$(brew --prefix libidn)`, then";
    assert_eq!(moves(prose, false, false), Some(vec!["libidn".to_string()]));
    assert_eq!(moves("make -C `pwd`/sub", false, false), None);
    assert_eq!(moves("make -C `pwd", false, false), None);
    // A binary file's reading: a computed target among control bytes is dropped, one on a clean
    // line refuses, a literal one counts.
    assert_eq!(moves("\u{1}x -C$Q y", false, true), Some(Vec::new()));
    assert_eq!(moves("x -C$Q y", false, true), None);
    assert_eq!(moves("x -C$Q y", false, false), None);
    assert_eq!(moves("\u{1f}cd\u{1e}`x", false, true), Some(Vec::new()));
    assert_eq!(moves("cd sub", false, true), Some(vec!["sub".to_string()]));
    assert_eq!(
        moves("\u{7f}ELF\0cd sub", false, true),
        Some(vec!["sub".to_string()])
    );
    // A compact package.json.
    let compact = "{\"scripts\":{\"a\":\"x\",\"s\":\"cd $INIT_CWD/sub && make\"}}";
    assert_eq!(moves(compact, true, false), Some(vec!["./sub".to_string()]));
    assert_eq!(moves(compact, false, false), None);
}

/// #556 round 9: a global install's `--prefix` only with an install command, a lone opening
/// backquote computed, a binary's text before its first NUL read as text, and a listed name
/// the text defines as a function or alias not exempt.
#[test]
fn round_nine_holes_refuse() {
    for text in [
        "npm --prefix \"$D\" run global",
        "npm --prefix \"$D\" -g run x",
        "npm --prefix=\"$D\" run x --global",
        "yarn --cwd \"$D\" add global",
        "yarn add x --prefix \"$D\"",
        "cd ` echo sub `",
        "cd \"` echo sub`\"",
        "cd `\necho sub`",
        "cp() { start-stop-daemon \"$@\"; }\ncp --chdir \"$D\" x",
        "function tar { start-stop-daemon \"$@\"; }\ntar --chdir \"$D\"",
        "alias install='start-stop-daemon'\ninstall --chdir \"$D\"",
        "exec -a tar start-stop-daemon --chdir \"$D\"",
    ] {
        assert_eq!(moves(text, false, false), None, "{text}");
    }
    for text in [
        "npm install --global --prefix \"$P\" x",
        "npm i -g --prefix \"$P\" x",
        "yarn global add x --prefix \"$P\"",
    ] {
        assert_eq!(moves(text, false, false), Some(Vec::new()), "{text}");
    }
    // A binary: its text before the first NUL is text, the rest a binary's.
    assert_eq!(moves("cd \"$D\"\n\0\u{ff}cd \"$E\"", false, true), None);
    assert_eq!(moves("\u{89}PNG\0cd `x", false, true), Some(Vec::new()));
    assert_eq!(
        moves("cd sub\0cd \"$E\"", false, true),
        Some(vec!["sub".to_string()])
    );
}

/// #556 round 10: no program's computed option value is exempt, a backquote opening inside the
/// value's word is computed, and in a binary file only a command holding control characters or
/// U+FFFD is noise.
#[test]
fn round_ten_holes_refuse() {
    for text in ["rsync --chdir \"$D\" a b", "cd sub` echo /inner`"] {
        assert_eq!(moves(text, false, false), None, "{text}");
    }
    assert_eq!(
        moves("x=`make -C sub`", false, false),
        Some(vec!["sub".to_string()])
    );
    for text in [
        "\0#!/bin/sh\ncd \"$D\"\nmake s",
        "#!/bin/sh\n: \0\ncd \"$D\"",
        "#!/bin/sh\ncd \"$D\"",
    ] {
        assert_eq!(moves(text, false, true), None, "{text:?}");
    }
    assert_eq!(moves("\u{1}\u{2}cd `x\u{3}", false, true), Some(Vec::new()));
    assert_eq!(moves("IHDR\u{fffd} -C$(x", false, true), Some(Vec::new()));
    assert_eq!(moves("IHDR -C$(x", false, true), None);
    // Control bytes in a text file aren't noise: an escape before a computed `cd` still refuses.
    assert_eq!(
        moves("printf '\u{1b}[1m'; cd \"$D\"\u{7}", false, false),
        None
    );
}

/// #556 round 11: an archive extractor's `-C`/`--directory`, bare or by a system path, is where
/// it unpacks; anything that can make the name another program turns that off for the text.
#[test]
fn an_extractor_s_destination_is_exempt_only_when_the_name_is_the_system_s() {
    for text in [
        "tar -xzf \"$work/archive.tar.gz\" -C \"$work/unpacked\"",
        "tar -xzf a.tgz -C $(TMP)",
        "FOO=1 sudo -u ci tar -C \"$T\" -xf a.tar",
        "/usr/bin/tar --directory=\"$T\" -xf a.tar",
        "bsdtar -xf a.tar -C\"$T\"",
        // A `PATH` change after it, outside a loop, or in a comment.
        "tar -C \"$D\" -xf a.tar\nPATH=\"$PWD/bin:$PATH\"\nexport PATH",
        "# PATH=bin:$PATH\ntar -C \"$D\" -xf a.tar",
    ] {
        assert_eq!(moves(text, false, false), Some(Vec::new()), "{text}");
    }
    for text in [
        "tar() { start-stop-daemon \"$@\"; }\ntar -C \"$D\" x",
        "function tar { make \"$@\"; }\ntar -C \"$D\"",
        "alias tar=make\ntar -C \"$D\"",
        "eval \"$DEF\"\ntar -C \"$D\"",
        "source ./defs.sh\ntar -C \"$D\"",
        ". ./defs.sh\ntar -C \"$D\"",
        "PATH=\"$PWD/bin:$PATH\"\ntar -C \"$D\"",
        "export PATH\ntar -C \"$D\"",
        "echo bin >> \"$GITHUB_PATH\"\ntar -C \"$D\"",
        "./tar -C \"$D\"",
        "for f in a b; do\n  tar -C \"$D\" -xf \"$f\"\n  PATH=\"bin:$PATH\"\ndone",
        "PATH=bin:$PATH tar -C \"$D\" -xf a.tar",
        "bin/tar -C \"$D\"",
        "env -C \"$D\" tar -xf a.tar",
        "tar --to-command=x --chdir \"$D\"",
    ] {
        assert_eq!(moves(text, false, false), None, "{text}");
    }
}

/// #556 round 11's review: `hash -p` and `enable` redefine, any bare `PATH` word changes it, a
/// loop after `!` or `time` is a loop, an escaped or single-quoted backquote opens nothing, and a
/// binary's comment isn't noise for the command before it.
#[test]
fn round_eleven_holes_refuse() {
    for text in [
        "hash -p \"$PWD/bin/tar\" tar\ntar -C \"$D\" -xf a.tar",
        "enable -f ./x.so tar\ntar -C \"$D\" -xf a.tar",
        "read PATH < f\ntar -C \"$D\" -xf a.tar",
        "IFS= read -r PATH\ntar -C \"$D\" -xf a.tar",
        "printf -v PATH %s bin\ntar -C \"$D\" -xf a.tar",
        "declare PATH=bin\ntar -C \"$D\" -xf a.tar",
        "! while true; do\n  tar -C \"$D\" -xf a.tar\n  PATH=bin\ndone",
        "time while true; do tar -C \"$D\" -xf a.tar; PATH=bin; done",
        "A=\\` cd sub` echo /inner`",
        "echo '`' cd sub` echo /inner`",
    ] {
        assert_eq!(moves(text, false, false), None, "{text}");
    }
    for text in [
        "echo \"$PATH\" \"${PATH}\"\ntar -C \"$D\" -xf a.tar",
        "echo \"no pinned $tool for $(uname -s)\"\ntar -C \"$D\" -xf a.tar\nPATH=\"x:$PATH\"",
    ] {
        assert_eq!(moves(text, false, false), Some(Vec::new()), "{text}");
    }
    assert_eq!(
        moves("x=\"it's\" `make -C sub`", false, false),
        Some(vec!["sub".to_string()])
    );
    for text in ["cd \"$D\" # \u{1b}[32m", "cd \"$D\" # \u{7}"] {
        assert_eq!(moves(text, false, true), None, "{text:?}");
    }
    assert_eq!(moves("\u{1}cd \"$D\" # x", false, true), Some(Vec::new()));
}
