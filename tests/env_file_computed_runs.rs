//! #994: a script or a makefile that builds a command from content the environment-file search
//! can't see fails closed, so the job always runs: a pipe into a shell or an interpreter, `eval`,
//! a substitution or a variable where a command or a script goes, or a shell reading computed
//! stdin. Ruby, Python and JavaScript count their pipes into a shell too. `.name` holds `w.sh`, and `tools/w.sh` writes
//! `$GITHUB_PATH`: no file names it. A later step runs `make`, and `bin/make` is the program
//! the write would put first.

mod support;

use support::fixture_repo::FixtureRepo;

fn repo(first: &str, files: &[(&str, &str)]) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!(
                "image: ubuntu-latest\ninputs: ['src/**']\nsteps:\n  - run: {}\n  - run: make\n",
                serde_json::to_string(first).unwrap()
            ),
        )
        .write("src/lib.rs", "pub fn one() {}\n")
        .write("bin/make", "#!/bin/sh\necho not make\n")
        .write(
            "tools/w.sh",
            "#!/bin/sh\necho \"$PWD/bin\" >> \"$GITHUB_PATH\"\n",
        )
        .write(".name", "w.sh\n");
    for (path, text) in files {
        repo.write(path, text);
    }
    repo.commit("a job");
    repo
}

fn hash(repo: &FixtureRepo) -> String {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// Whether editing `bin/make` moves the job's hash.
fn moves(first: &str, files: &[(&str, &str)]) -> bool {
    let repo = repo(first, files);
    let before = hash(&repo);
    repo.write("bin/make", "#!/bin/sh\necho changed\n");
    repo.commit("an edit");
    before != hash(&repo)
}

/// The scripts each form's case runs: `scripts/a.sh`, run by the first step.
fn script_moves(script: &str) -> bool {
    moves("sh scripts/a.sh", &[("scripts/a.sh", script)])
}

#[test]
fn a_pipe_into_a_shell_runs_what_it_reads() {
    for script in [
        "sed 's,^,sh tools/,' .name | sh\n",
        "sed 's,^,sh tools/,' .name | bash -s\n",
        "sed 's,^,sh tools/,' .name | zsh\n",
        "sed 's,^,sh tools/,' .name | dash\n",
        "sed 's,^,sh tools/,' .name | /bin/sh\n",
        "sed 's,^,sh tools/,' .name | sudo sh\n",
        "sed 's,^,sh tools/,' .name |& sh\n",
        "sed 's,^,sh tools/,' .name | source /dev/stdin\n",
        "sed 's,^,sh tools/,' .name | . /dev/stdin\n",
        "sed 's,^,tools/,' .name | xargs sh\n",
        "sed 's,^,tools/,' .name | xargs -n 1 bash\n",
        "echo x | sh -n\n",
    ] {
        assert!(script_moves(script), "{script}");
    }
}

#[test]
fn eval_of_a_computed_string_runs_it() {
    for script in [
        "eval \"sh tools/$(cat .name)\"\n",
        "N=$(cat .name)\neval sh tools/$N\n",
        "eval `sed 's,^,sh tools/,' .name`\n",
        "x=1; eval \"$x\" \"sh tools/$(cat .name)\"\n",
    ] {
        assert!(script_moves(script), "{script}");
    }
}

#[test]
fn a_substitution_where_a_command_or_script_goes_runs_it() {
    for script in [
        "sh \"tools/$(cat .name)\"\n",
        "bash tools/$(cat .name)\n",
        "sh \"$(find tools -name 'w*')\"\n",
        "source \"tools/$(cat .name)\"\n",
        ". tools/`cat .name`\n",
        "bash -c \"$(sed 's,^,sh tools/,' .name)\"\n",
        "sh <(sed 's,^,sh tools/,' .name)\n",
        "\"$(find tools -name 'w*')\"\n",
        "tools/$(cat .name)\n",
        "true && $(sed 's,^,tools/,' .name)\n",
        "if true; then `sed 's,^,tools/,' .name`; fi\n",
        "CI=1 \"$(find tools -name 'w*')\"\n",
    ] {
        assert!(script_moves(script), "{script}");
    }
}

#[test]
fn a_variable_as_the_command_or_the_script_runs_it() {
    for script in [
        "TOOL=tools/$(cat .name); sh \"$TOOL\"\n",
        "TOOL=\"sh tools/$(cat .name)\"\n$TOOL\n",
        "for f in tools/w*; do sh \"$f\"; done\n",
        "d=tools\nbash \"$d/$(cat .name)\"\n",
        "f=tools/$(cat .name)\n. \"$f\"\n",
    ] {
        assert!(script_moves(script), "{script}");
    }
}

#[test]
fn a_shell_reading_computed_stdin_runs_it() {
    for script in [
        "sh <<< \"sh tools/$(cat .name)\"\n",
        "bash < <(sed 's,^,sh tools/,' .name)\n",
        "bash <<EOF\nsh tools/$(cat .name)\nEOF\n",
    ] {
        assert!(script_moves(script), "{script}");
    }
    assert!(!script_moves("bash <<'EOF'\necho \"$(date)\"\nEOF\n"));
}

#[test]
fn a_pipe_into_another_interpreter_runs_it() {
    for script in [
        "printf 'import os\\nos.system(\"sh tools/%s\")\\n' \"$(cat .name)\" | python3\n",
        "printf 'system(\"sh tools/%s\")' \"$(cat .name)\" | ruby\n",
        "printf 'require(\"child_process\").execSync(\"sh tools/%s\")' \"$(cat .name)\" | node\n",
        "sed 's,^,sh tools/,' .name | \"$SHELL\"\n",
        "sed 's,^,sh tools/,' .name | busybox sh\n",
        "sed 's,^,sh tools/,' .name | parallel\n",
    ] {
        assert!(script_moves(script), "{script}");
    }
}

#[test]
fn other_languages_hand_computed_content_to_a_shell() {
    let ruby = "task :s do\n  sh \"sed 's,^,sh tools/,' .name | sh\"\nend\n";
    assert!(moves("rake s", &[("Rakefile", ruby)]), "{ruby}");
    let python = "import os\nos.system(\"sed 's,^,sh tools/,' .name | sh\")\n";
    assert!(
        moves("python3 scripts/a.py", &[("scripts/a.py", python)]),
        "{python}"
    );
    let node = "require('child_process').execSync(\"sed 's,^,sh tools/,' .name | bash\")\n";
    assert!(
        moves("node scripts/a.js", &[("scripts/a.js", node)]),
        "{node}"
    );
}

#[test]
fn a_composite_actions_run_step_is_read_as_shell() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "image: ubuntu-latest\ninputs: ['src/**']\nsteps:\n  - uses: ./.github/actions/setup\n  - run: make\n",
        )
        .write(
            ".github/actions/setup/action.yml",
            "name: setup\nruns:\n  using: composite\n  steps:\n    - run: sed 's,^,sh tools/,' .name | sh\n      shell: bash\n",
        )
        .write("src/lib.rs", "pub fn one() {}\n")
        .write("bin/make", "#!/bin/sh\necho not make\n")
        .write(
            "tools/w.sh",
            "#!/bin/sh\necho \"$PWD/bin\" >> \"$GITHUB_PATH\"\n",
        )
        .write(".name", "w.sh\n");
    repo.commit("a job");
    let before = hash(&repo);
    repo.write("bin/make", "#!/bin/sh\necho changed\n");
    repo.commit("an edit");
    assert_ne!(before, hash(&repo));
}

#[test]
fn make_runs_computed_content_too() {
    for makefile in [
        "X := $(shell sed 's,^,sh tools/,' .name | sh)\ns:\n\techo plain\n",
        "s:\n\tsed 's,^,sh tools/,' .name | sh\n",
        "s:\n\tsh \"$$(find tools -name 'w*')\"\n",
        "s:\n\t$$(sed 's,^,tools/,' .name)\n",
        "s:\n\teval \"sh tools/$$(cat .name)\"\n",
        // An even run of backslashes ends the line, so the substitution is a command.
        "s:\n\techo a\\\\\n\t$$(sed 's,^,tools/,' .name)\n",
    ] {
        assert!(moves("make s", &[("Makefile", makefile)]), "{makefile}");
    }
}

#[test]
fn a_step_that_runs_computed_content_runs() {
    for first in [
        "sed 's,^,sh tools/,' .name | sh",
        "sh \"tools/$(cat .name)\"",
        "eval \"sh tools/$(cat .name)\"",
    ] {
        assert!(moves(first, &[]), "{first}");
    }
}

#[test]
fn literal_runs_and_plain_substitutions_are_followed() {
    for script in [
        "echo \"today is $(date)\"\nX=$(cat .name)\nexport Y=`cat .name`\n",
        "sh tools/plain.sh | tee log\nps | grep sh\ntrue || sh tools/plain.sh\n",
        "eval \"set -e\"\nbash -c 'echo hi'\nsh tools/plain.sh \"$(date)\"\n",
        "if [ \"$(uname)\" = Linux ]; then echo linux; fi\n# eval \"$(cat .name)\" | sh\n",
        "exec \"$@\"\n",
        "cat > out.env <<EOF\nX=$(date)\nEOF\ncurl -s x | python3 -c 'import sys'\n",
        // A continued line's substitution is the command's argument.
        "python3 -m pytest \\\n  $(find tests -name migrations) \\\n  -q\n",
    ] {
        assert!(
            !moves(
                "sh scripts/a.sh",
                &[("scripts/a.sh", script), ("tools/plain.sh", "echo plain\n")]
            ),
            "{script}"
        );
    }
    let makefile = "s:\n\t$(MAKE) -C sub s\n\tsh $(SCRIPT)\n\t$(eval X := 1)\n\techo $$(date)\n\
                    \tpython3 -m pytest \\\n\t\t$$(find tests -name migrations) \\\n\t\t-q\n";
    assert!(
        !moves(
            "make s",
            &[
                ("Makefile", makefile),
                ("sub/Makefile", "s:\n\techo plain\n")
            ]
        ),
        "{makefile}"
    );
}
