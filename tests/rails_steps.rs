//! #431: steps from a large Rails CI that cigen reads. Each names the program it runs literally,
//! so the job's hash holds that program, and changing it makes the job run.

mod support;

use support::fixture_repo::FixtureRepo;

/// A job, inputs `src/**`, whose one step runs `run`.
fn repo(run: &str) -> FixtureRepo {
    let body: String = run.lines().map(|line| format!("      {line}\n")).collect();
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!(
                "image: ubuntu-latest\ninputs: ['src/**']\nsteps:\n  - name: Row\n    run: |\n{body}"
            ),
        )
        .write("src/lib.rb", "module Lib; end\n")
        .write("bin/rails", "#!/usr/bin/env ruby\n")
        .write("bin/turbo_rspec", "#!/usr/bin/env ruby\n")
        .write("spec/system/home_spec.rb", "describe 'home' do; end\n");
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

/// The step is read, and changing `path` moves the job's hash.
fn read_and_moves(run: &str, path: &str) {
    let repo = repo(run);
    if let Err(error) = repo.try_generate() {
        panic!("{run}\n{error}");
    }
    let before = hash(&repo);
    repo.write(path, "# changed\n");
    repo.commit("a change");
    assert_ne!(before, hash(&repo), "{run}: {path}");
}

const JEMALLOC: &str = "LD_PRELOAD=/usr/lib/x86_64-linux-gnu/libjemalloc.so.2";

/// Row 6: a subshell around a literal `bin/rails runner` after `!`.
#[test]
fn a_boot_check_in_a_subshell_is_read() {
    read_and_moves(
        "if ! (SKIP_DB=1 bin/rails runner \"puts 'booted'\"); then\n  echo failed\n  exit 1\nfi",
        "bin/rails",
    );
}

/// Row 7: a system library preloaded into `ruby`, which runs inline text from the config.
#[test]
fn a_preloaded_ruby_with_inline_text_is_read() {
    let run =
        format!("{JEMALLOC} ruby --disable=gems -v -e 'puts \"YJIT: #{{RubyVM::YJIT.enabled?}}\"'");
    let repo = repo(&run);
    if let Err(error) = repo.try_generate() {
        panic!("{error}");
    }
}

/// Row 8: a preloaded project script given a literal spec directory.
#[test]
fn a_preloaded_spec_runner_is_read() {
    let run = format!("{JEMALLOC} bin/turbo_rspec --use-runtime-info spec/system");
    read_and_moves(&run, "bin/turbo_rspec");
    read_and_moves(&run, "spec/system/home_spec.rb");
}

/// Row 10: an expression only in a copy's destination name.
#[test]
fn an_expression_in_a_destination_name_is_read() {
    let repo = repo("cp tmp/report.json tmp/report-1-${{ job.check_run_id }}.json");
    if let Err(error) = repo.try_generate() {
        panic!("{error}");
    }
}

/// What a row reads around must still be refused: a preloaded library inside the project, and
/// an expression that names the program.
#[test]
fn the_same_steps_with_a_project_path_are_refused() {
    for run in [
        "LD_PRELOAD=lib/hook.so bin/turbo_rspec spec/system",
        "LD_PRELOAD=$PWD/lib/hook.so ruby -v",
        "${{ github.event.inputs.runner }} spec/system",
        "if ! (SKIP_DB=1 $RUNNER runner \"puts 'booted'\"); then exit 1; fi",
    ] {
        assert!(repo(run).try_generate().is_err(), "{run}");
    }
}
