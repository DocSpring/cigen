//! A task runner's file names a script beside it by its own directory: make's `$(CURDIR)`, where
//! `make` runs, and Ruby's `__dir__`, the task file's directory (#705). The environment-file
//! search follows the script, so a write in it counts.

mod support;

use support::fixture_repo::FixtureRepo;

const WRITER: &str = "#!/bin/sh\necho TOOL=fast >> \"$GITHUB_ENV\"\n";
const QUIET: &str = "#!/bin/sh\necho setting up\n";

/// `cigen hash --job test`, twice, for a job running `command` then `make`, with `files`: equal
/// when the job can skip.
fn skippable(command: &str, files: &[(&str, &str)]) -> bool {
    skippable_with(command, files, "")
}

/// A project whose job `test` runs `command` then `make`, with `fields` added to the job
/// (`strict_inputs: false`), and `files`.
fn repo_with(command: &str, files: &[(&str, &str)], fields: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
             image: ubuntu-latest\n{fields}        \
             inputs: ['src/**']\n        steps:\n          - run: {command}\n          - run: make\n"
        ),
    )
    .write("src/lib.rs", "pub fn one() {}\n");
    for (path, text) in files {
        repo.write(path, text);
    }
    repo.commit("a job");
    repo
}

/// [`skippable`], with `fields` added to the job.
fn skippable_with(command: &str, files: &[(&str, &str)], fields: &str) -> bool {
    let repo = repo_with(command, files, fields);
    let hash = || {
        let output = (support::cigen().current_dir(repo.path()))
            .args(["hash", "--job", "test"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        output.stdout
    };
    hash() == hash()
}

/// The script writes the environment file: the job can't skip. It writes none: it still can.
fn follows(command: &str, task_file: (&str, &str), script: &str) {
    assert!(
        !skippable(command, &[task_file, (script, WRITER)]),
        "{command}: {task_file:?}"
    );
    assert!(
        skippable(command, &[task_file, (script, QUIET)]),
        "{command}: {task_file:?}"
    );
}

#[test]
fn make_follows_a_script_by_curdir() {
    for recipe in [
        "\tsh $(CURDIR)/scripts/env.sh\n",
        "\tsh ${CURDIR}/scripts/env.sh\n",
        "\t$(CURDIR)/scripts/env.sh\n",
        "\t. \"$(CURDIR)/scripts/env.sh\"\n",
    ] {
        let makefile = format!("setup:\n{recipe}");
        follows("make setup", ("Makefile", &makefile), "scripts/env.sh");
    }
}

/// Run in `sub` (`cd sub && make`, or `make -C sub`), make's `$(CURDIR)` is `sub`. The strict
/// reader refuses `make -C` before the search, so the job never skips with it; set aside under
/// `strict_inputs: false`, the search still follows `sub/Makefile`.
#[test]
fn make_in_a_subdirectory_puts_curdir_there() {
    let makefile = ("sub/Makefile", "setup:\n\tsh $(CURDIR)/scripts/env.sh\n");
    follows("cd sub && make setup", makefile, "sub/scripts/env.sh");
    // Set aside, a step's write is a note: it names the script `$(CURDIR)` led to.
    let lenient = "        strict_inputs: false\n";
    let files = [makefile, ("sub/scripts/env.sh", WRITER)];
    let repo = repo_with("make -C sub setup", &files, lenient);
    let output = (support::cigen().current_dir(repo.path()))
        .args(["explain", "test"])
        .output()
        .unwrap();
    let explained = String::from_utf8_lossy(&output.stdout);
    assert!(
        explained.contains("`sub/Makefile` → `sub/scripts/env.sh`, which names one"),
        "{explained}"
    );
    // The script at the root isn't the one `$(CURDIR)` names from `sub`.
    let files = [
        makefile,
        ("scripts/env.sh", WRITER),
        ("sub/scripts/env.sh", QUIET),
    ];
    assert!(skippable("cd sub && make setup", &files));
}

#[test]
fn rake_follows_a_script_by_dunder_dir() {
    for task in [
        "task(:setup) { sh \"#{__dir__}/scripts/env.sh\" }\n",
        "task :setup do\n  sh File.join(__dir__, \"scripts\", \"env.sh\")\nend\n",
        "task :setup do\n  sh File.join(__dir__, 'scripts/env.sh')\nend\n",
        "task :setup do\n  system(File.expand_path(\"scripts/env.sh\", __dir__))\nend\n",
    ] {
        follows("rake setup", ("Rakefile", task), "scripts/env.sh");
    }
}

/// In `lib/tasks`, `__dir__` is `lib/tasks`.
#[test]
fn a_rake_file_in_lib_tasks_resolves_dunder_dir_from_there() {
    let task = "task(:setup) { sh \"#{__dir__}/../../scripts/env.sh\" }\n";
    let files = [("Rakefile", "require_relative 'config/application'\n")];
    for (script, expected) in [(WRITER, false), (QUIET, true)] {
        let mut all = files.to_vec();
        all.push(("lib/tasks/setup.rake", task));
        all.push(("scripts/env.sh", script));
        assert_eq!(skippable("rake setup", &all), expected);
    }
}

/// `$(CURDIR)` is where make runs, in a makefile the root one includes too: `make/common.mk`'s
/// `$(CURDIR)/scripts/env.sh` is the root's `scripts/env.sh`, never `make/scripts/env.sh`
/// (#705's review).
#[test]
fn an_included_makefile_puts_curdir_where_make_runs() {
    let makefile = ("Makefile", "include make/common.mk\n");
    let common = ("make/common.mk", "setup:\n\tsh $(CURDIR)/scripts/env.sh\n");
    for (script, expected) in [(WRITER, false), (QUIET, true)] {
        let files = [makefile, common, ("scripts/env.sh", script)];
        assert_eq!(skippable("make setup", &files), expected, "make setup");
    }
    // The path is relative to the root (`./scripts/env.sh`), and a name is also looked up from
    // the file's own directory, so a `make/scripts/env.sh` would be read as well. That reads one
    // script too many, which can only make the job run.
}
