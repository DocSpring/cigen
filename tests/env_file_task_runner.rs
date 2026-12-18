//! A task runner's files (a `Rakefile`, every `lib/tasks/*.rake`) hold many tasks a step doesn't
//! run, so a file reached through them writes an environment file only by its text. Discourse's
//! `lib/tasks/autospec.rake` runs a developer script that `cd`s to a computed directory, and
//! that made every `bin/rake` step, and every step after one, always run. A literal write there
//! still counts, and the same script named by a step is still read strictly.

mod support;

use support::fixture_repo::FixtureRepo;

const BIN_RAKE: &str = "#!/usr/bin/env ruby\nrequire_relative \"../config/boot\"\nrequire \"rake\"\nRake.application.run\n";
const BIN_RAILS: &str = "#!/usr/bin/env ruby\nAPP_PATH = File.expand_path(\"../config/application\", __dir__)\nrequire_relative \"../config/boot\"\nrequire \"rails/commands\"\n";
const AUTOSPEC: &str = "task :autospec do\n  Open3.popen3(\"spec/regenerate_docs\")\nend\n";
const REGENERATE: &str = "#!/bin/sh\ndir=\"${BASE}/docs/\"\n(cd $dir ; sh ${dir}changed.sh)\n";

/// `cigen hash --job test`, twice, for a job running `commands` then `make`, with a Rails-like
/// project holding `files` too: equal when the job can skip.
fn skippable(commands: &[&str], files: &[(&str, &str)]) -> bool {
    let steps: String = (commands.iter().chain(["make"].iter()))
        .map(|command| format!("          - run: {command}\n"))
        .collect();
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
             inputs: ['src/**']\n        steps:\n{steps}"
        ),
    )
    .write("src/lib.rs", "pub fn one() {}\n")
    .write("bin/rake", BIN_RAKE)
    .write("config/boot.rb", "require \"bundler/setup\"\n")
    .write("Rakefile", "require_relative \"config/application\"\n")
    .write("config/application.rb", "module App; end\n");
    for (path, text) in files {
        repo.write(path, text);
    }
    repo.commit("a job");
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

#[test]
fn a_computed_path_in_a_task_file_does_not_taint_rake_steps() {
    let files = [
        ("lib/tasks/autospec.rake", AUTOSPEC),
        ("spec/regenerate_docs", REGENERATE),
        ("bin/rails", BIN_RAILS),
    ];
    for command in [
        "bin/rake db:create",
        "rake db:create",
        "bin/rails runner 'x'",
    ] {
        assert!(skippable(&[command], &files), "{command}");
    }
}

#[test]
fn a_literal_write_in_a_task_file_still_counts() {
    for (path, text) in [
        (
            "lib/tasks/env.rake",
            "task :env do\n  sh \"echo X=1 >> $GITHUB_ENV\"\nend\n",
        ),
        (
            "Rakefile",
            "task :path do\n  File.write(ENV['GITHUB_PATH'], 'bin')\nend\n",
        ),
        ("lib/tasks/autospec.rake", AUTOSPEC),
    ] {
        let mut files = vec![(path, text)];
        // The script the task file names writes it.
        if path == "lib/tasks/autospec.rake" {
            files.push(("spec/regenerate_docs", "echo X=1 >> \"$GITHUB_ENV\"\n"));
        }
        assert!(!skippable(&["bin/rake db:create"], &files), "{path}");
    }
}

/// Named by a step, the script is read strictly, whether or not a task file reached it first.
#[test]
fn the_same_script_named_by_a_step_is_read_strictly() {
    let files = [
        ("lib/tasks/autospec.rake", AUTOSPEC),
        ("spec/regenerate_docs", REGENERATE),
    ];
    assert!(!skippable(&["sh spec/regenerate_docs"], &files));
    assert!(!skippable(
        &["bin/rake db:create", "sh spec/regenerate_docs"],
        &files
    ));
}

/// A script that a script the step names runs, outside any task runner's files, is read
/// strictly too.
#[test]
fn a_script_a_named_script_runs_is_read_strictly() {
    let files = [
        ("tools/a.sh", "sh tools/b.sh\n"),
        ("tools/b.sh", REGENERATE),
    ];
    assert!(!skippable(&["sh tools/a.sh"], &files));
}

/// A `Makefile` is a task runner's file too: a recipe's computed `cd` doesn't count, a literal
/// write does.
#[test]
fn a_makefile_recipe_counts_by_its_text() {
    let quiet = ("tools/b.sh", "echo b\n");
    let computed = "SUBDIR = sub\nt:\n\tcd $(SUBDIR) && sh ../tools/b.sh\n";
    assert!(skippable(&["make t"], &[("Makefile", computed), quiet]));
    let written = "t:\n\techo X=1 >> $$GITHUB_ENV\n";
    assert!(!skippable(&["make t"], &[("Makefile", written), quiet]));
}

/// A script run by a computed path beside a literal one in the same task file (#683's review): the
/// literal script is still read, and its write counts. With a script that writes none, the
/// computed word alone doesn't refuse.
fn reads_the_literal_writer(command: &str, file: (&str, &str)) {
    let writer = ("scripts/env.sh", "#!/bin/sh\necho X=1 >> \"$GITHUB_ENV\"\n");
    let quiet = ("scripts/env.sh", "echo setting up\n");
    assert!(!skippable(&[command], &[file, writer]), "{command}");
    assert!(skippable(&[command], &[file, quiet]), "{command}");
}

#[test]
fn a_computed_script_in_package_json_still_reads_the_literal_writer() {
    let npm = "{\"scripts\":{\"lint\":\"sh $TOOLS/lint.sh\",\"setup\":\"sh scripts/env.sh\"}}\n";
    reads_the_literal_writer("npm run setup", ("package.json", npm));
}

#[test]
fn a_computed_script_in_a_rakefile_still_reads_the_literal_writer() {
    let rakefile = "task :lint do\n  sh \"$TOOLS/lint.sh\"\nend\ntask :setup do\n  sh \"scripts/env.sh\"\nend\n";
    reads_the_literal_writer("rake setup", ("Rakefile", rakefile));
}
