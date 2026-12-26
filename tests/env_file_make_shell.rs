//! #570: a make variable whose value comes from `$(shell ...)`, `$(file <...)` or `!=` names a
//! program only at run time, from a file or a command the search doesn't read. When a recipe
//! uses such a variable the search fails closed, so the job always runs. A later step runs
//! `make`, and `bin/make` is the program a `$GITHUB_PATH` write would put first.

mod support;

use support::fixture_repo::FixtureRepo;

fn repo(files: &[(&str, &str)]) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "image: ubuntu-latest\ninputs: ['src/**']\nsteps:\n  - run: make s\n  - run: make\n",
        )
        .write("src/lib.rs", "pub fn one() {}\n")
        .write("bin/make", "#!/bin/sh\necho not make\n")
        .write(
            "tools/w.sh",
            "#!/bin/sh\necho \"$PWD/bin\" >> \"$GITHUB_PATH\"\n",
        )
        .write(".tool", "w.sh\n");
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
fn moves(files: &[(&str, &str)]) -> bool {
    let repo = repo(files);
    let before = hash(&repo);
    repo.write("bin/make", "#!/bin/sh\necho changed\n");
    repo.commit("an edit");
    before != hash(&repo)
}

#[test]
fn a_recipe_runs_a_variable_set_by_a_command() {
    for makefile in [
        "TOOL := $(shell cat .tool)\ns:\n\tsh tools/$(TOOL)\n",
        "TOOL = ${shell cat .tool}\ns:\n\t@sh tools/${TOOL} --quiet\n",
        "TOOL != cat .tool\ns:\n\t-sh tools/$(TOOL)\n",
        "TOOL := $(file <.tool)\ns:\n\tsh tools/$(TOOL)\n",
        "TOOL := $(shell ls tools | head -n 1)\ns:\n\tsh tools/$(TOOL)\n",
        "TOOL := $(shell cat .tool)\nRUN = sh tools/$(TOOL)\ns:\n\tcd src && $(RUN)\n",
        "export TOOL := $(shell cat .tool)\ns:\n\tsh \"tools/$$TOOL\"\n",
        "s:\n\tsh tools/$(shell cat .tool)\n",
        "TOOL := $(shell cat .tool)\nX := $(shell sh tools/$(TOOL))\ns:\n\techo plain\n",
        "TOOL := $(shell cat .tool)\nX = $(shell sh tools/$(TOOL))\nifeq ($(X),y)\nendif\ns:\n\techo plain\n",
        "TOOL := $(shell cat .tool)\nX = $(shell sh tools/$(TOOL))\ns:\n\t@echo $(X)\n",
        "T != cat .tool\nifeq ($(shell sh tools/$(T)),)\nendif\ns:\n\techo plain\n",
        "TOOL := $(shell cat .tool)\nN = $(subst x,,TOxOL)\ns:\n\tsh tools/$($(N))\n",
    ] {
        assert!(moves(&[("Makefile", makefile)]), "{makefile}");
    }
    let split = [
        ("Makefile", "include tool.mk\ns:\n\tsh tools/$(TOOL)\n"),
        ("tool.mk", "TOOL := $(shell cat .tool)\n"),
    ];
    assert!(moves(&split), "{split:?}");
}

#[test]
fn a_variable_set_by_a_command_only_in_messages_and_tests_is_followed() {
    let makefile = "UNAME := $(shell uname -s)\nVERSION := $(shell cat VERSION)\n\
                    ifeq ($(UNAME),Darwin)\nOPEN = open\nendif\n\
                    s:\n\t@echo \"building $(VERSION)\"\n\t# for $(UNAME)\n\techo plain\n";
    assert!(!moves(&[("Makefile", makefile)]), "{makefile}");
}
