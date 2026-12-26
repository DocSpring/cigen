use super::{runs_computed as content, runs_variable};

/// Either search: what counts wherever it's reached, or a variable as the command or the script.
fn runs_computed(file: &str, text: &str) -> bool {
    content(file, text) || runs_variable(file, text)
}

fn script(text: &str) -> bool {
    runs_computed("scripts/a.sh", text)
}

#[test]
fn a_variable_counts_only_as_a_computed_path() {
    for (file, text) in [
        ("scripts/a.sh", "sh \"$f\""),
        ("scripts/a.sh", "$TOOL --x"),
        ("Rakefile", "sh \"$TOOLS/lint.sh\""),
        ("lib/tasks/a.rake", "sh \"sh tools/#{name}\""),
    ] {
        assert!(
            runs_variable(file, text) && !content(file, text),
            "{file}: {text}"
        );
    }
    for (file, text) in [
        ("scripts/a.sh", "sh \"$(cat .name)\""),
        ("scripts/a.sh", "cat .name | sh"),
        ("Rakefile", "sh \"cat .name | sh\""),
    ] {
        assert!(
            content(file, text) && !runs_variable(file, text),
            "{file}: {text}"
        );
    }
}

#[test]
fn content_run_by_a_shell_is_computed() {
    for line in [
        "cat .name | sh",
        "cat .name | bash -s",
        "cat .name |& sh",
        "cat .name | sudo -E sh",
        "cat .name | env A=1 /bin/bash",
        "cat .name | source /dev/stdin",
        "cat .name | xargs -n 1 sh",
        "echo x | sh -n",
        "eval \"$(cat .name)\"",
        "(eval $x)",
        "eval `cat .name`",
        "sh \"tools/$(cat .name)\"",
        "bash -c \"$(cat .name)\"",
        "sh <(cat .name)",
        ". tools/`cat .name`",
        "\"$(find tools -type f)\"",
        "tools/$(cat .name) --x",
        "true && $(cat .name)",
        "if `cat .name`; then :; fi",
        "CI=1 \"$(cat .name)\"",
        "x=$( $(cat .name) )",
    ] {
        assert!(script(line), "{line}");
    }
    for line in [
        "X := $(shell cat .name | sh)",
        "\tsh \"$$(cat .name)\"",
        "\t$$(cat .name)",
        "\teval \"$$(cat .name)\"",
        "\teval $(CMD)",
        "\t$$TOOL --x",
        "\tfor f in tools/*; do sh \"$$f\"; done",
    ] {
        assert!(runs_computed("Makefile", line), "{line}");
    }
}

#[test]
fn a_variable_as_the_command_or_the_script_is_computed() {
    for line in [
        "TOOL=$(cat .tool); $TOOL",
        "\"$TOOL\" --x",
        "${TOOL:-x}",
        "for f in tools/*; do sh \"$f\"; done",
        "bash \"$d/run\"",
        "source \"$VENV/bin/activate\"",
        ". $f",
        "sh -c \"$CMD\"",
        "true && \"$f\"",
        "$PYTHON x.py",
        "sudo $TOOL",
        ". \"$HOME/work/r/r/env\"",
        "\"$HOME/../x\"",
        "dir=$HOME/.cache\ndir=tools\nexec \"$dir/x\"",
        "dir=$HOME/work/r\nexec \"$dir/x\"",
    ] {
        assert!(script(line), "{line}");
    }
    for line in [
        "exec \"$@\"",
        "\"$@\"",
        "$@",
        "\"$*\"",
        "sh \"$0\" path",
        "\"$0\" again",
        ". \"$HOME/.cargo/env\"",
        "\"$HOME/.cargo/bin/cargo\" build",
        "[ \"$x\" = y ]",
        "echo \"$x\"",
        "x=\"$y\"",
        "sh -c 'echo $1' _ x",
        "dir=${XDG_CACHE_HOME:-$HOME/.cache}/tools/$tool-$v\nexec \"$dir/$tool\" \"$@\"",
        "t=\"$RUNNER_TEMP/bin\"\n\"${t}/x\" --y",
    ] {
        assert!(!script(line), "{line}");
    }
}

#[test]
fn an_interpreter_reading_computed_stdin_is_computed() {
    for text in [
        "sh <<< \"$(cat .name)\"",
        "bash <<< $x",
        "bash < <(cat .name)",
        "sh < \"$f\"",
        "python3 < `cat .name`",
        "bash <<EOF\nsh tools/$(cat .name)\nEOF\n",
        "bash -s <<-EOF\n\t$CMD\n\tEOF\n",
        "python3 - <<END\nimport os; os.system('$X')\nEND\n",
    ] {
        assert!(script(text), "{text}");
    }
    for text in [
        "bash <<'EOF'\nsh tools/$(cat .name)\nEOF\n",
        "bash <<\"EOF\"\n$X\nEOF\n",
        "bash <<\\EOF\n$X\nEOF\n",
        "cat > out.env <<EOF\n$X=1\n$(date)\nEOF\n",
        "bash < tools/plain.sh",
        "grep x <<< \"$(cat .name)\"",
    ] {
        assert!(!script(text), "{text}");
    }
}

#[test]
fn a_pipe_into_another_interpreter_is_computed() {
    for line in [
        "cat .name | python3",
        "cat .name | python",
        "cat .name | python3.12 -",
        "cat .name | ruby",
        "cat .name | node",
        "cat .name | perl -w",
        "cat .name | php",
        "cat .name | pwsh",
        "cat .name | \"$SHELL\"",
        "cat .name | $SHELL",
        "cat .name | ${SHELL}",
        "cat .name | busybox sh",
        "cat .name | parallel",
        "cat .name | parallel -j 4",
        "cat .name | xargs python3",
        "cat .name | xargs -I{} node {}",
    ] {
        assert!(script(line), "{line}");
    }
    for line in [
        "curl -s x | python3 -c 'import json,sys; print(json.load(sys.stdin))'",
        "cat x.json | python3 -m json.tool",
        "cat x | ruby -ne 'puts $_'",
        "cat x | node -p 'x'",
        "cat x | perl -pe 's/a/b/'",
        "cat x | parallel echo {}",
        "cat x | shellcheck -",
    ] {
        assert!(!script(line), "{line}");
    }
}

#[test]
fn other_languages_count_their_pipes_and_shell_arguments() {
    for (file, text) in [
        ("Rakefile", "sh \"cat .name | sh\"\n"),
        ("lib/tasks/a.rake", "sh \"sh tools/#{name}\"\n"),
        ("tools/a.py", "os.system(\"cat .name | sh\")\n"),
        (
            "tools/a.py",
            "subprocess.run(f\"bash tools/{name}\", shell=True)\n",
        ),
        ("tools/a.js", "execSync(\"cat .name | bash\")\n"),
        ("tools/a.mjs", "execSync(`sh ${dir}/x.sh`)\n"),
        ("tools/a.ts", "execSync(\"cat .name | xargs sh\")\n"),
        ("tools/a.pl", "system(\"sh $script\");\n"),
        (
            "tools/run",
            "#!/usr/bin/env python3\nos.system('cat x | sh')\n",
        ),
    ] {
        assert!(runs_computed(file, text), "{file}: {text}");
    }
    for (file, text) in [
        ("tools/a.rb", "x = `cat .name`\neval(x)\n"),
        ("tools/a.py", "# cat x | sh\nprint(a | b)\n"),
        ("tools/a.js", "// cat x | sh\nconst a = b || sh;\n"),
        ("tools/a.pl", "print \"x\" . $y;\n"),
        ("Rakefile", "sh \"cargo build\"\n"),
        ("src/main.rs", "/// Holds it (`memory`): `cat x | sh`.\n"),
        ("README.md", "Run `cat x | sh` (`$TOOL`).\n"),
        ("action.yml", "runs:\n  steps:\n    - run: cat x | sh\n"),
    ] {
        assert!(!runs_computed(file, text), "{file}: {text}");
    }
}

#[test]
fn only_shell_is_read_as_shell() {
    assert!(runs_computed(
        "tools/run",
        "#!/usr/bin/env bash\ncat x | sh\n"
    ));
    assert!(runs_computed("tools/run", "#!/bin/sh\n$TOOL\n"));
    assert!(!runs_computed(
        "tools/run",
        "#!/usr/bin/env python3\n$TOOL\n"
    ));
    assert!(runs_computed(
        "package.json",
        "{\"scripts\":{\"a\":\"cat x | sh\"}}"
    ));
    assert!(runs_computed("justfile", "a:\n    cat x | sh\n"));
}

#[test]
fn literal_runs_and_plain_substitutions_arent() {
    for line in [
        "echo \"today is $(date)\"",
        "X=$(cat .name)",
        "export Y=`cat .name`",
        "local z=$(cat .name)",
        "sh tools/plain.sh | tee log",
        "ps | grep sh",
        "true || sh tools/plain.sh",
        "cat x | shellcheck -",
        "eval \"set -e\"",
        "bash -c 'echo hi'",
        "sh tools/plain.sh \"$(date)\"",
        "if [ \"$(uname)\" = Linux ]; then echo linux; fi",
        "# eval \"$(cat .name)\" | sh",
        "label=$(basename \"$(dirname \"$x\")\")",
        "root=\"$(cd \"$(dirname \"$0\")/..\" && pwd)\"",
        "config=${HOST:-$(grep -v x .dev-host)}",
        "ssh h \"echo \\$(du -sh target)\"",
    ] {
        assert!(!script(line), "{line}");
    }
    for line in [
        "\t$(MAKE) -C sub s",
        "\tsh $(SCRIPT)",
        "\tsh $<",
        "\t$(CC) -o $@ $^",
        "$(eval X := 1)",
        "\techo $$(date)",
        "VERSION := $(shell git describe)",
    ] {
        assert!(!runs_computed("Makefile", line), "{line}");
    }
}

/// A backslash-newline joins lines as the shell joins them: a substitution on a continued line
/// is an argument, and a command after the join still counts.
#[test]
fn continued_lines_read_as_one() {
    for text in [
        "python3 -m pytest \\\n  $(find tests -name migrations) \\\n  -m migrations\n",
        "echo 'a \\\n$(cat x)'\n",
        "echo 'a \\\nrm -rf x'\n",
    ] {
        assert!(!script(text), "{text}");
    }
    let make =
        "t:\n\tpython3 -m pytest \\\n\t\t$$(find tests -name migrations) \\\n\t\t-m migrations\n";
    assert!(!runs_computed("Makefile", make), "{make}");
    for text in [
        // An even run of backslashes ends the line: the next line is a command.
        "echo a\\\\\n$(cat x)\n",
        // A comment's backslash continues nothing.
        "# see \\\n$(cat x)\n",
        "echo a # see \\\n$(cat x)\n",
        // Joined, a pipe into a shell still counts.
        "cat x \\\n  | sh\n",
        "echo \"a \\\n$(cat x | sh)\"\n",
        // In single quotes the newline is the string's; the quote ends and a command follows.
        "echo 'a \\\n' ; $(cat x)\n",
        // A line still open at the end is read as it stands.
        "echo a\n$(cat x) \\",
        // A heredoc body an interpreter reads isn't joined.
        "sh <<EOF\necho \\\n$(cat x)\nEOF\n",
        "sh <<EOF\necho $(cat x) \\\nEOF\n",
    ] {
        assert!(script(text), "{text}");
    }
    let make = "t:\n\techo a\\\\\n\t$$(cat x)\n";
    assert!(runs_computed("Makefile", make), "{make}");
}
