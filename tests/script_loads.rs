//! #631: a Ruby or shell script loads other files (`require_relative "lib/format"`,
//! `. "$(dirname "$0")/common.sh"`). cigen derives them, so a job that runs the script reruns when
//! a helper it loads changes. Before, it skipped, and the run it skipped would have changed.

mod support;

use serde_json::Value;
use std::path::Path;
use support::fixture_repo::FixtureRepo;
use support::partial_clone::{PartialClone, git, serve};

/// A job whose inputs are the two entry scripts only, and one that runs them as steps.
const CONFIG: &str = "provider: github\nworkflows:\n  ci:\n    jobs:\n      build:\n        \
    image: ruby:latest\n        inputs: ['tools/report.rb', 'scripts/ci/check.sh']\n        \
    steps:\n          - run: echo build\n      named:\n        image: ruby:latest\n        \
    steps:\n          - run: ruby tools/report.rb\n          - run: bash scripts/ci/check.sh\n";

/// An invented project: a report tool with a library, and a check script with shared helpers.
fn origin(report: &str, check: &str) -> FixtureRepo {
    let origin = FixtureRepo::new();
    origin
        .write("cigen.yml", CONFIG)
        .write("tools/report.rb", report)
        .write("tools/lib/format.rb", "FORMAT = 1\n")
        .write("tools/lib/table.rb", "TABLE = 1\n")
        .write("scripts/ci/check.sh", check)
        .write("scripts/shared/common.sh", "COMMON=1\n")
        .write("scripts/shared/colors.sh", "COLORS=1\n")
        .write("docs/notes.md", "notes 1\n");
    serve(&origin);
    origin.commit("initial");
    origin
}

fn simple() -> FixtureRepo {
    origin(
        "require_relative \"lib/format\"\nputs FORMAT\n",
        "#!/bin/sh\nset -e\n. \"$(dirname \"$0\")/../shared/common.sh\"\necho \"$COMMON\"\n",
    )
}

fn cigen(dir: &Path, args: &[&str]) -> String {
    let output = support::cigen()
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// The job's hash in a full and in a sparse checkout (only the entry scripts and the config),
/// which agree.
fn both(origin: &FixtureRepo, job: &str) -> String {
    let full = PartialClone::new(origin, &["/*"], false);
    let sparse = PartialClone::new(
        origin,
        &["/tools/report.rb", "/scripts/ci/", "/cigen.yml"],
        true,
    );
    let hash = cigen(&full.path(), &["hash", "--job", job]);
    assert_eq!(
        hash,
        cigen(&sparse.path(), &["hash", "--job", job]),
        "full and sparse"
    );
    hash
}

fn edit(origin: &FixtureRepo, path: &str, contents: &str) {
    origin.write(path, contents);
    git(origin.path(), &["add", "--all"]);
    origin.commit("edit");
}

fn explain(origin: &FixtureRepo, job: &str) -> Value {
    let full = PartialClone::new(origin, &["/*"], false);
    serde_json::from_str(&cigen(&full.path(), &["explain", job, "--format", "json"])).unwrap()
}

fn loaded_by(explained: &Value) -> Vec<(String, String)> {
    explained["derived"]["files"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|file| file["reason"] == "loaded")
        .map(|file| {
            (
                file["path"].as_str().unwrap().to_string(),
                file["by"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

#[test]
fn an_edit_to_a_file_a_ruby_script_loads_moves_the_hash() {
    let origin = simple();
    let before = both(&origin, "build");
    edit(&origin, "docs/notes.md", "notes 2\n");
    assert_eq!(before, both(&origin, "build"), "a file nothing loads");
    edit(&origin, "tools/lib/table.rb", "TABLE = 2\n");
    assert_eq!(before, both(&origin, "build"), "a library file not loaded");
    edit(&origin, "tools/lib/format.rb", "FORMAT = 2\n");
    assert_ne!(before, both(&origin, "build"), "the loaded file");
}

#[test]
fn an_edit_to_a_file_a_shell_script_sources_moves_the_hash() {
    let origin = simple();
    let before = both(&origin, "build");
    edit(&origin, "scripts/shared/colors.sh", "COLORS=2\n");
    assert_eq!(before, both(&origin, "build"), "a helper not sourced");
    edit(&origin, "scripts/shared/common.sh", "COMMON=2\n");
    assert_ne!(before, both(&origin, "build"), "the sourced helper");
}

/// The scripts a job's steps run load files too, not only its declared inputs.
#[test]
fn a_script_a_step_runs_counts_its_loads() {
    let origin = simple();
    let before = both(&origin, "named");
    edit(&origin, "tools/lib/format.rb", "FORMAT = 2\n");
    let after_ruby = both(&origin, "named");
    assert_ne!(before, after_ruby, "loaded by the Ruby step's script");
    edit(&origin, "scripts/shared/common.sh", "COMMON=2\n");
    assert_ne!(
        after_ruby,
        both(&origin, "named"),
        "sourced by the shell step's script"
    );
}

/// A chain of loads is followed to its end, and one that loops back ends.
#[test]
fn loads_are_followed_however_deep_and_a_cycle_ends() {
    let origin = origin(
        "require_relative 'lib/format'\n",
        ". \"$(dirname \"$0\")/../shared/common.sh\"\n",
    );
    edit(&origin, "tools/lib/format.rb", "require_relative 'table'\n");
    edit(
        &origin,
        "tools/lib/table.rb",
        "require_relative '../report'\nTABLE = 1\n",
    );
    // In a sourced file `$0` is still check.sh, so `$(dirname "$0")` is `scripts/ci`.
    edit(
        &origin,
        "scripts/shared/common.sh",
        ". \"$(dirname \"$0\")/../shared/colors.sh\"\n",
    );
    let before = both(&origin, "build");
    edit(
        &origin,
        "tools/lib/table.rb",
        "require_relative '../report'\nTABLE = 2\n",
    );
    let after_table = both(&origin, "build");
    assert_ne!(before, after_table, "two loads deep");
    edit(&origin, "scripts/shared/colors.sh", "COLORS=2\n");
    assert_ne!(
        after_table,
        both(&origin, "build"),
        "sourced by a sourced file"
    );
    let loaded = loaded_by(&explain(&origin, "build"));
    assert_eq!(
        loaded,
        [
            (
                "scripts/shared/colors.sh".into(),
                "scripts/shared/common.sh".into()
            ),
            (
                "scripts/shared/common.sh".into(),
                "scripts/ci/check.sh".into()
            ),
            ("tools/lib/format.rb".into(), "tools/report.rb".into()),
            ("tools/lib/table.rb".into(), "tools/lib/format.rb".into()),
        ],
        "{loaded:?}"
    );
}

/// A variable holding the script's directory, the usual way scripts find their helpers.
#[test]
fn a_variable_holding_the_scripts_directory_is_followed() {
    let origin = origin(
        "load File.expand_path('lib/format.rb', __dir__)\n",
        "ROOT_DIR=\"$(cd \"$(dirname \"$0\")/../..\" && pwd)\"\n\
         source \"$ROOT_DIR/scripts/shared/common.sh\"\n",
    );
    let before = both(&origin, "build");
    edit(&origin, "scripts/shared/common.sh", "COMMON=2\n");
    let after_shell = both(&origin, "build");
    assert_ne!(before, after_shell, "sourced through a variable");
    edit(&origin, "tools/lib/format.rb", "FORMAT = 2\n");
    assert_ne!(
        after_shell,
        both(&origin, "build"),
        "loaded with File.expand_path"
    );
}

/// A load whose file is already an input adds nothing: the job hashes as it did before.
#[test]
fn a_loaded_file_already_in_the_inputs_hashes_once() {
    let with = origin("require_relative 'report'\n", "echo hi\n");
    let without = origin("puts 1\n", "echo hi\n");
    edit(&with, "tools/report.rb", "require_relative 'report'\n");
    assert!(loaded_by(&explain(&with, "build")).is_empty());
    assert!(loaded_by(&explain(&without, "build")).is_empty());
}

/// What cigen can't resolve, or what's outside the project, adds nothing and doesn't make the job
/// always run: the hash stays stable.
#[test]
fn loads_cigen_cant_resolve_add_nothing() {
    let origin = origin(
        "require 'json'\nrequire \"#{ENV['X']}/lib/format\"\n",
        ". \"$HOME/.cargo/env\"\nsource /etc/os-release\n. \"$LIB/common.sh\"\n",
    );
    let before = both(&origin, "build");
    assert_eq!(before, both(&origin, "build"), "a stable hash");
    edit(&origin, "tools/lib/format.rb", "FORMAT = 2\n");
    assert_eq!(
        before,
        both(&origin, "build"),
        "not loaded by a literal path"
    );
    assert!(loaded_by(&explain(&origin, "build")).is_empty());
}

#[test]
fn explain_names_the_file_that_loads_each_one() {
    let origin = simple();
    let full = PartialClone::new(&origin, &["/*"], false);
    let text = cigen(&full.path(), &["explain", "build"]);
    assert!(
        text.contains("tools/lib/format.rb (loaded by tools/report.rb)"),
        "{text}"
    );
    assert!(
        text.contains("scripts/shared/common.sh (loaded by scripts/ci/check.sh)"),
        "{text}"
    );
}

/// A script reached through a link loads from where the link leads, as Ruby does: an edit to what
/// it loads reruns the job.
#[cfg(unix)]
#[test]
fn a_script_reached_through_a_link_counts_its_loads() {
    let origin = simple();
    origin.write(
        "cigen.yml",
        &CONFIG.replace(
            "['tools/report.rb', 'scripts/ci/check.sh']",
            "['bin/report']",
        ),
    );
    std::fs::create_dir_all(origin.path().join("bin")).unwrap();
    std::os::unix::fs::symlink("../tools/report.rb", origin.path().join("bin/report")).unwrap();
    git(origin.path(), &["add", "--all"]);
    origin.commit("link");
    let full = PartialClone::new(&origin, &["/*"], false);
    let before = cigen(&full.path(), &["hash", "--job", "build"]);
    edit(&origin, "tools/lib/format.rb", "FORMAT = 2\n");
    let full = PartialClone::new(&origin, &["/*"], false);
    assert_ne!(before, cigen(&full.path(), &["hash", "--job", "build"]));
}

/// A project in `app/` of a larger repository, whose scripts load files from beyond `app/`.
fn nested(check: &str, report: &str) -> FixtureRepo {
    let origin = FixtureRepo::new();
    origin
        .write(
            "app/cigen.yml",
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      build:\n        image: ruby:latest\n        \
             inputs: ['scripts/check.sh', 'tools/r.rb']\n        steps:\n          - run: echo build\n",
        )
        .write("app/scripts/check.sh", check)
        .write("app/tools/r.rb", report)
        .write("shared/lib.sh", "LIB=1\n")
        .write("shared/x.rb", "X = 1\n");
    serve(&origin);
    origin.commit("initial");
    origin
}

fn nested_hash(origin: &FixtureRepo) -> String {
    let full = PartialClone::new(origin, &["/*"], false);
    cigen(&full.path().join("app"), &["hash", "--job", "build"])
}

/// A load that climbs out of the project with `..` into the repository round it counts: that
/// file changes with the commit (review of #639, x10 and x11).
#[test]
fn a_load_into_the_repository_round_the_project_counts() {
    let origin = nested(
        ". \"$(dirname \"$0\")/../../shared/lib.sh\"\n",
        "require_relative '../../shared/x'\n",
    );
    let before = nested_hash(&origin);
    assert_eq!(before, nested_hash(&origin), "a stable hash");
    edit(&origin, "shared/lib.sh", "LIB=2\n");
    let after_shell = nested_hash(&origin);
    assert_ne!(before, after_shell, "sourced from beyond the project");
    edit(&origin, "shared/x.rb", "X = 2\n");
    assert_ne!(
        after_shell,
        nested_hash(&origin),
        "required from beyond the project"
    );
}

/// A loop of links where a load leads adds nothing, and never overflows the stack (review of
/// #639, y03 and y05); nor does a step that runs a looping link (y02).
#[cfg(unix)]
#[test]
fn a_loop_of_links_at_a_loaded_path_adds_nothing() {
    let origin = FixtureRepo::new();
    origin
        .write(
            "cigen.yml",
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      build:\n        image: ruby:latest\n        \
             inputs: ['tools/r.rb', 'scripts/c.sh']\n        steps:\n          - run: echo build\n      \
             step:\n        image: ruby:latest\n        steps:\n          - run: sh scripts/self.sh\n",
        )
        .write("tools/r.rb", "require_relative 'a'\n")
        .write("scripts/c.sh", ". scripts/self.sh\n");
    std::os::unix::fs::symlink("b.rb", origin.path().join("tools/a.rb")).unwrap();
    std::os::unix::fs::symlink("a.rb", origin.path().join("tools/b.rb")).unwrap();
    std::os::unix::fs::symlink("self.sh", origin.path().join("scripts/self.sh")).unwrap();
    serve(&origin);
    origin.commit("initial");
    let full = PartialClone::new(&origin, &["/*"], false);
    let hash = cigen(&full.path(), &["hash", "--job", "build"]);
    assert_eq!(hash, cigen(&full.path(), &["hash", "--job", "build"]));
    let output = support::cigen()
        .current_dir(full.path())
        .args(["hash", "--job", "step"])
        .output()
        .unwrap();
    assert!(
        !String::from_utf8_lossy(&output.stderr).contains("overflow"),
        "{output:?}"
    );
}

/// Only the scripts a step runs and the files the inputs name one by one are read: a file under a
/// glob is an input already, and reading every one would read a project's whole tree.
#[test]
fn files_under_a_glob_arent_read_for_loads() {
    let origin = FixtureRepo::new();
    origin
        .write(
            "cigen.yml",
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      build:\n        image: ruby:latest\n        \
             inputs: ['tools/**']\n        steps:\n          - run: echo build\n",
        )
        .write("tools/report.rb", "require_relative '../lib/format'\n")
        .write("lib/format.rb", "FORMAT = 1\n");
    serve(&origin);
    origin.commit("initial");
    assert!(loaded_by(&explain(&origin, "build")).is_empty());
}

/// A `require_relative` whose path cigen can't work out can only name a project file, so the job
/// runs: its hash is a value used once.
#[test]
fn a_require_relative_cigen_cant_read_makes_the_job_run() {
    let origin = origin("require_relative \"#{ENV['LIB']}/format\"\n", "echo hi\n");
    let full = PartialClone::new(&origin, &["/*"], false);
    let first = cigen(&full.path(), &["hash", "--job", "build"]);
    assert_ne!(first, cigen(&full.path(), &["hash", "--job", "build"]));
}

/// A path from the working directory counts from a step's own `working-directory` too, though
/// that's not a directory on the way to the script (review of #639, s12).
#[test]
fn a_path_from_a_steps_working_directory_counts() {
    let origin = FixtureRepo::new();
    origin
        .write(
            "cigen.yml",
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      build:\n        image: ruby:latest\n        \
             steps:\n          - working-directory: sub\n            run: bash ../scripts/check.sh\n",
        )
        .write("scripts/check.sh", ". ./lib.sh\n")
        .write("sub/lib.sh", "L=1\n");
    serve(&origin);
    origin.commit("initial");
    let full = PartialClone::new(&origin, &["/*"], false);
    let before = cigen(&full.path(), &["hash", "--job", "build"]);
    edit(&origin, "sub/lib.sh", "L=2\n");
    let full = PartialClone::new(&origin, &["/*"], false);
    assert_ne!(before, cigen(&full.path(), &["hash", "--job", "build"]));
}

/// #789: a regex in a script that matches `require_relative` calls isn't one, so the job's hash
/// is the same each time.
#[test]
fn a_regex_that_matches_require_relative_lets_the_job_skip() {
    let origin = origin(
        "REQUIRE_RELATIVE = /^\\s*require_relative\\s+['\"]([^'\"]+)['\"]/\nputs 1\n",
        "echo hi\n",
    );
    let full = PartialClone::new(&origin, &["/*"], false);
    let first = cigen(&full.path(), &["hash", "--job", "build"]);
    assert_eq!(first, cigen(&full.path(), &["hash", "--job", "build"]));
}
