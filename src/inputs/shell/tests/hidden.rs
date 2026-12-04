//! Findings of the independent review of PR #26: each one hid a toolchain from a narrowed job.

use super::*;

#[test]
fn runner_subcommands_read_what_they_run() {
    let files = [("ci.sh", "#!/bin/sh\ngo test ./...\n")];
    for text in [
        "bundle exec make test",
        "npx make",
        "pnpm exec make",
        "pnpm --filter web exec make",
        "yarn dlx make",
        "npm exec -- make",
        "uv run make",
        "poetry run make",
        "pipx run make",
        "corepack make",
    ] {
        assert!(opaque(&read(text, &files)), "{text}");
    }
    for text in [
        "pnpm exec ./ci.sh",
        "uv run ./ci.sh",
        "bundle exec sh ci.sh",
    ] {
        assert!(families(&read(text, &files)).contains(&"go"), "{text}");
    }
    // These run code cigen can't see: an alias, a project binary, generated commands.
    for text in [
        "cargo xtask ci",
        "cargo run --bin tool",
        "go run ./cmd/x",
        "go generate ./...",
    ] {
        assert!(opaque(&read(text, &files)), "{text}");
    }
    let seen = read(
        "cargo test && cargo clippy -- -D warnings && cargo +nightly fmt",
        &files,
    );
    assert!(!opaque(&seen), "{seen:?}");
}

#[test]
fn only_a_real_heredoc_hides_lines() {
    let files = [("deploy.sh", "#!/bin/sh\ngo build\n")];
    for text in [
        "echo \"Deploying << pipeline.git.branch >>\"\n./deploy.sh",
        "# cat <<EOF\n./deploy.sh",
        "echo '<<EOF'\n./deploy.sh",
        "cat <<< \"$x\"\n./deploy.sh",
    ] {
        assert_eq!(families(&read(text, &files)), ["go"], "{text}");
    }
    // A command after a real heredoc is read.
    let seen = read("cat > notes.txt <<'EOF'\nmake\nEOF\n./deploy.sh", &files);
    assert_eq!(families(&seen), ["go"], "{seen:?}");
    assert!(!opaque(&seen), "{seen:?}");
    // An unquoted CircleCI parameter is a template cigen can't see into, and a heredoc that
    // never ends hides the rest.
    assert!(opaque(&read(
        "echo << parameters.target >>\n./deploy.sh",
        &files
    )));
    assert!(opaque(&read("cat <<EOF\n./deploy.sh", &files)));
}

#[test]
fn combined_shell_flags_with_c_are_opaque() {
    // `make` here is a harmless script in the project, but `-c` runs `make` from `PATH`, and
    // `-s` reads commands from the input and passes `make` as an argument.
    let files = [("make", "#!/bin/sh\necho fine\n")];
    for text in [
        "bash -lc make",
        "sh -ec make",
        "bash -euc make",
        "bash -s make",
    ] {
        assert!(opaque(&read(text, &files)), "{text}");
    }
}

#[test]
fn a_cd_in_a_subshell_stays_there() {
    for text in [
        "(cd web && echo hi)\nsh check.sh",
        "(\n  cd web\n)\nsh check.sh",
        "cd web | cat\nsh check.sh",
        "x=$(cd web && pwd)\nsh check.sh",
    ] {
        let seen = read(text, TWO_CHECKS);
        assert!(
            seen.is_empty() || opaque(&seen),
            "{text}: read web/check.sh as if the cd had stayed: {seen:?}"
        );
        assert!(
            !families(&seen).contains(&"ruby") || opaque(&seen),
            "{text}: {seen:?}"
        );
    }
}

#[test]
fn commands_hidden_in_arguments_are_opaque() {
    for text in [
        "trap 'make clean' EXIT",
        "git submodule foreach make",
        "git bisect run make",
        "git rebase --exec make main",
        "git rebase -x make main",
        "git my-alias",
        "awk 'BEGIN { system(\"make\") }'",
        "awk '{ \"make\" | getline v }'",
        "sed -e 's/x/make/e' file",
        "sed -f script.sed file",
        "echo ${X:-$(make v)}",
        "diff <(make a) b",
        "tar --to-command=make -xf a.tar",
    ] {
        assert!(opaque(&read(text, &[])), "{text}");
    }
    let seen = read(
        "git fetch --depth 1 && git diff --exit-code && sed -i 's/a/b/' f && awk '{print $1}' f",
        &[],
    );
    assert!(seen.is_empty(), "{seen:?}");
}

#[test]
fn a_family_command_in_another_directory_says_where() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("web")).unwrap();
    let mut reader = Reader::new(dir.path());
    reader.step(
        "cd web && pnpm install && cd .. && cargo test",
        "a step",
        StepDir::Root,
    );
    assert!(
        reader.dirs.contains(&("node", "web".to_string())),
        "{:?}",
        reader.dirs
    );
    assert!(
        reader.dirs.contains(&("rust", String::new())),
        "{:?}",
        reader.dirs
    );
    // A toolchain run where cigen can't tell is opaque: its pins could be anywhere.
    assert!(opaque(&read("cd \"$DIR\" && cargo test", &[])));
}
