//! `make X` runs X's recipe and its prerequisites' recipes, not every recipe in the makefile.
//! The search for writes to `$GITHUB_PATH`, `$GITHUB_ENV` or `$BASH_ENV` reads only those (and
//! every line make reads as it parses the file), and reads the whole file wherever it can't
//! tell what runs. `tools/w.sh` writes `$GITHUB_PATH`, and a later step runs `lint`, which the
//! write would put first: editing `bin/lint` moves the hash only when the search found the
//! writer.

mod support;

use support::fixture_repo::FixtureRepo;

const WRITER: &str = "echo \"$PWD/bin\" >> \"$GITHUB_PATH\"\n";

/// The writer only in `b`'s recipe, which `make a` doesn't run.
const BASE: &str = "a:\n\techo a\nb:\n\tsh tools/w.sh\n";

/// A job whose first step is `first` (with `env`, YAML lines under `env:` when not empty), and
/// whose second runs `lint`.
fn repo(first: &str, env: &str, files: &[(&str, &str)]) -> FixtureRepo {
    let repo = FixtureRepo::new();
    let env = match env {
        "" => String::new(),
        env => format!("    env:\n{env}"),
    };
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!(
                "image: ubuntu-latest\ninputs: ['src/**']\nsteps:\n  - run: {}\n{env}  - run: lint\n",
                serde_json::to_string(first).unwrap()
            ),
        )
        .write("src/lib.rs", "pub fn one() {}\n")
        .write("tools/w.sh", WRITER)
        .write("tools/m.sh", "make a\n")
        .write("bin/lint", "#!/bin/sh\necho lint\n");
    for (path, text) in files {
        repo.write(path, text);
    }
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

/// Whether the search reached the writer: editing `bin/lint` moves the hash.
fn reached(repo: FixtureRepo) -> bool {
    repo.commit("a job");
    let before = hash(&repo);
    repo.write("bin/lint", "#!/bin/sh\necho changed\n");
    repo.commit("an edit");
    before != hash(&repo)
}

fn follows(first: &str, makefile: &str) -> bool {
    reached(repo(first, "", &[("Makefile", makefile)]))
}

/// Each row's makefile, run as `first`, must (`want`) or mustn't reach the writer.
fn check(want: bool, rows: &[(&str, String)]) {
    let wrong: Vec<_> = (rows.iter())
        .filter(|(first, makefile)| follows(first, makefile) != want)
        .collect();
    assert!(wrong.is_empty(), "want followed = {want}: {wrong:#?}");
}

fn rows<'a>(first: &'a str, makefiles: &[&str]) -> Vec<(&'a str, String)> {
    (makefiles.iter())
        .map(|makefile| (first, (*makefile).to_string()))
        .collect()
}

#[test]
fn only_the_targets_a_step_runs_are_read() {
    check(false, &rows("make a", &[BASE]));
    check(true, &rows("make b", &[BASE]));
    check(true, &rows("make a b", &[BASE]));
    check(true, &rows("make a && make b", &[BASE]));
}

/// The options that change nothing make reads or runs.
#[test]
fn listed_options_keep_the_targets() {
    let firsts = [
        "make -j 4 a",
        "make -j4 a",
        "make --jobs=4 a",
        "make -k a",
        "make --keep-going a",
        "make -s a",
        "make --silent a",
        "make --quiet a",
        "make --no-print-directory a",
        "make -B a",
        "make --always-make a",
        "gmake a",
    ];
    let table: Vec<_> = (firsts.iter())
        .map(|first| (*first, BASE.to_string()))
        .collect();
    check(false, &table);
}

/// A write in a prerequisite's recipe runs, however it's reached.
#[test]
fn prerequisites_are_read() {
    check(
        true,
        &rows(
            "make a",
            &[
                "a: b\n\techo a\nb:\n\tsh tools/w.sh\n",
                "a: | b\n\techo a\nb:\n\tsh tools/w.sh\n",
                "a: c\n\techo a\nc: b\n\techo c\nb:\n\tsh tools/w.sh\n",
                "a:\n\t$(MAKE) b\nb:\n\tsh tools/w.sh\n",
                "a:\n\t${MAKE} -s b\nb:\n\tsh tools/w.sh\n",
                "a:\n\tmake b\nb:\n\tsh tools/w.sh\n",
                "B = b\na: $(B)\n\techo a\nb:\n\tsh tools/w.sh\n",
                "B := b\na: ${B}\n\techo a\nb:\n\tsh tools/w.sh\n",
                // A second line for `a` adds a prerequisite.
                "a: c\n\techo a\nc:\n\techo c\nb:\n\tsh tools/w.sh\na: b\n",
                // A header with several targets, and a grouped one.
                "a x: b\n\techo a\nb:\n\tsh tools/w.sh\n",
                "a x &: b\n\techo a\nb:\n\tsh tools/w.sh\n",
                // The writer in the recipe of a rule `a` shares with another target.
                "x a:\n\tsh tools/w.sh\nb:\n\techo b\n",
            ],
        ),
    );
}

/// What make runs as it reads the file, for any target, and a value a recipe expands.
#[test]
fn what_make_runs_as_it_parses_is_read() {
    check(
        true,
        &rows(
            "make a",
            &[
                "V := $(shell sh tools/w.sh)\na:\n\techo a\n",
                "V = $(shell sh tools/w.sh)\na:\n\techo $(V)\n",
                "RUN = sh tools/w.sh\na:\n\t$(RUN)\nb:\n\techo b\n",
                "define RUN\nsh tools/w.sh\nendef\na:\n\t$(call RUN)\nb:\n\techo b\n",
                "a: export X = $(shell sh tools/w.sh)\na:\n\techo a\n",
                // A `define` body is a value, never a rule or a recipe.
                "a:\n\techo a\ndefine T\nx:\n\tsh tools/w.sh\nendef\n",
            ],
        ),
    );
}

/// A recipe runs through blank lines, comments and conditionals, up to the next line that
/// isn't one of its own.
#[test]
fn a_recipe_ends_at_the_next_line_of_its_own() {
    check(
        true,
        &rows(
            "make a",
            &[
                "a:\n\techo a\n\n# step two\nifeq ($(X),y)\n\tsh tools/w.sh\nelse\n\techo n\nendif\nb:\n\techo b\n",
                "a:\n\techo a \\\n\t  && sh tools/w.sh\nb:\n\techo b\n",
            ],
        ),
    );
    check(
        false,
        &rows(
            "make a",
            &[
                "a:\n\techo a\nb:\n\techo b\nifeq (1,1)\n\tsh tools/w.sh\nendif\n",
                "a:\n\techo a\nX = 1\nb:\n\techo b\n\tsh tools/w.sh\n",
                // A comment inside `b`'s recipe doesn't end it.
                "a:\n\techo a\nb:\n\techo b\n# then\n\tsh tools/w.sh\n",
            ],
        ),
    );
    // An inline recipe stays in its header, which is always read: it reads more, never less.
    check(
        true,
        &rows("make a", &["a: ; echo a\nb: ; sh tools/w.sh\n"]),
    );
}

/// Where the step's command can't be read, the whole makefile is.
#[test]
fn an_unread_invocation_reads_every_target() {
    let firsts = [
        "make",
        "make $T",
        "make \"$T\"",
        "make a*",
        "make -f Makefile a",
        "make --file=Makefile a",
        "make -e a",
        "make -I inc a",
        "make --eval='x:' a",
        "make X=1 a",
        "make -n a",
        "make -C . a",
        "make -w a",
        "MAKEFLAGS=-e make a",
        "export MAKEFILES=x.mk; make a",
        // Exported to a script that runs make.
        "export MAKEFLAGS=-k; sh tools/m.sh",
    ];
    let table: Vec<_> = (firsts.iter())
        .map(|first| (*first, BASE.to_string()))
        .collect();
    check(true, &table);
    // Set in the step's `env:`.
    for env in [
        "      MAKEFLAGS: -e\n",
        "      MAKEFILES: x.mk\n",
        "      GNUMAKEFLAGS: -e\n",
        "      MAKEFLAGS: -k\n",
        "      SHELL: /bin/bash\n",
    ] {
        let repo = repo("make a", env, &[("Makefile", BASE), ("x.mk", "")]);
        assert!(reached(repo), "{env}");
    }
}

/// Set in the job's `env:`.
#[test]
fn make_variables_in_the_job_env_read_every_target() {
    for env in ["MAKEFLAGS: -e", "MAKEFILES: x.mk", "MAKEFLAGS: -k"] {
        let repo = repo("make a", "", &[("Makefile", BASE), ("x.mk", "")]);
        repo.write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!(
                "image: ubuntu-latest\ninputs: ['src/**']\nenv:\n  {env}\nsteps:\n  - run: make a\n  - run: lint\n"
            ),
        );
        assert!(reached(repo), "{env}");
    }
    // A job's `env:` given by an expression may set any of them.
    let expression = repo("make a", "", &[("Makefile", BASE)]);
    expression.write(
        ".cigen/workflows/ci/jobs/test.yml",
        "image: ubuntu-latest\ninputs: ['src/**']\ngithub:\n  env: ${{ fromJSON(vars.MAKE_ENV) }}\nsteps:\n  - run: make a\n  - run: lint\n",
    );
    assert!(reached(expression), "an expression");
    // The same job without it reads only `a`.
    let quiet = repo("make a", "", &[("Makefile", BASE)]);
    quiet.write(
        ".cigen/workflows/ci/jobs/test.yml",
        "image: ubuntu-latest\ninputs: ['src/**']\nenv:\n  CI_LEVEL: '1'\nsteps:\n  - run: make a\n  - run: lint\n",
    );
    assert!(!reached(quiet));
}

/// Lines that change what a target runs, from anywhere in the file.
#[test]
fn file_wide_forms_read_every_target() {
    let lines = [
        "include x.mk\n",
        "-include x.mk\n",
        "sinclude x.mk\n",
        "X = $(MAKECMDGOALS)\n",
        "MAKEFLAGS += -k\n",
        ".DEFAULT:\n\techo default\n",
        ".SUFFIXES: .c .o\n",
        ".c.o:\n\techo c\n",
        ".RECIPEPREFIX = >\n",
        "$(eval X := 1)\n",
        "SHELL = /bin/bash\n",
        "SHELL := tools/sh\n",
        "a: SHELL = tools/sh\n",
        ".SHELLFLAGS = -ec\n",
        ".SECONDEXPANSION:\n",
        "c$(X):\n\techo c\n",
    ];
    let table: Vec<_> = (lines.iter())
        .map(|line| ("make a", format!("{line}{BASE}")))
        .collect();
    check(true, &table);
    // `.ONESHELL` changes how a recipe runs, not which.
    check(false, &rows("make a", &[&format!(".ONESHELL:\n{BASE}")]));
}

/// A target make may build by a rule this doesn't read line by line.
#[test]
fn a_target_without_one_explicit_rule_reads_every_target() {
    check(
        true,
        &rows(
            "make a",
            &[
                // A pattern rule that matches it.
                "%:\n\techo any\nb:\n\tsh tools/w.sh\n",
                "a%:\n\techo any\nb:\n\tsh tools/w.sh\n",
                // A static pattern rule.
                "a x: %: %.y\n\techo a\nb:\n\tsh tools/w.sh\n",
                // A double-colon rule.
                "a::\n\techo a\nb:\n\tsh tools/w.sh\n",
                // A prerequisite with no rule: make's built-in rules may build it.
                "a: c\n\techo a\nb:\n\tsh tools/w.sh\n",
                // No rule for the goal itself.
                "x:\n\techo x\nb:\n\tsh tools/w.sh\n",
            ],
        ),
    );
    // A pattern rule that matches no reached target changes nothing.
    check(
        false,
        &rows(
            "make a",
            &[
                &format!("%.o: %.c\n\techo cc\n{BASE}"),
                &format!("a%a:\n\techo cc\n{BASE}"),
            ],
        ),
    );
}

/// A recursive make whose goals can't be read.
#[test]
fn an_unread_recursion_reads_every_target() {
    check(
        true,
        &rows(
            "make a",
            &[
                "a:\n\t$(MAKE) $(T)\nb:\n\tsh tools/w.sh\n",
                "a:\n\t$(MAKE)\nb:\n\tsh tools/w.sh\n",
                "a:\n\t$(MAKE) -f other.mk c\nb:\n\tsh tools/w.sh\n",
                "a:\n\t$(MAKE) -C sub c\nb:\n\tsh tools/w.sh\n",
            ],
        ),
    );
}

/// A prerequisite whose value this can't read.
#[test]
fn an_unread_prerequisite_reads_every_target() {
    let tail = "\techo a\nc:\n\techo c\nb:\n\tsh tools/w.sh\n";
    let heads = [
        "a: $(shell echo c)\n",
        "B ?= c\na: $(B)\n",
        "B = c\nB += d\na: $(B)\n",
        "B = c\nB = d\na: $(B)\n",
        "ifeq (1,1)\nB = c\nendif\na: $(B)\n",
        "B = $(C)\nC = c\na: $(B)\n",
        "a: $(B)\n",
    ];
    let table: Vec<_> = (heads.iter())
        .map(|head| ("make a", format!("{head}{tail}")))
        .collect();
    check(true, &table);
}

/// A value set once, after a conditional closes, still expands a prerequisite.
#[test]
fn a_value_after_a_conditional_expands() {
    check(
        false,
        &rows(
            "make a",
            &[
                "ifeq (1,1)\nX = 1\nendif\nB = c\na: $(B)\n\techo a\nc:\n\techo c\nb:\n\tsh tools/w.sh\n",
            ],
        ),
    );
}

/// make reads the first of `GNUmakefile`, `makefile` and `Makefile` that exists.
#[test]
fn the_makefile_make_reads_is_the_one_read() {
    let other = "a:\n\tsh tools/w.sh\n";
    let plain = "a:\n\techo a\n";
    for (read, unread) in [("GNUmakefile", "Makefile"), ("makefile", "Makefile")] {
        let quiet = repo("make a", "", &[(read, plain), (unread, other)]);
        assert!(!reached(quiet), "{read} over {unread}");
        let writes = repo("make a", "", &[(read, other), (unread, plain)]);
        assert!(reached(writes), "{read} writes");
    }
}
