//! `narrow_inputs` and `toolchains` (#338): by default a job hashes every toolchain's lockfiles
//! and pins. A job that states its toolchains hashes only theirs, plus those of every toolchain
//! whose command its steps name. Each scenario runs the generated workflow in mockci, changes
//! one toolchain's file, and checks whether the job runs again: one test per way a narrowed job
//! could skip wrongly, the accepted one included.

mod support;

use cigen_mockci::Simulator;
use std::os::unix::fs::PermissionsExt;
use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

/// A repository with every toolchain's files, whose `test` job has `job` (config text) and runs
/// `command`. `top` goes at the top of the config.
fn fixture(top: &str, job: &str, command: &str) -> FixtureRepo {
    let repo = files();
    repo.write(".cigen/config.yml", &format!("provider: github\n{top}"))
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!(
                "image: ubuntu-latest\ninputs: \"src/**\"\n{job}steps:\n  - run:\n      \
                 name: Run tests\n      command: |\n        {}\n",
                command.replace('\n', "\n        ")
            ),
        )
        .generate();
    repo
}

fn files() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write("Cargo.lock", "version = 4\n")
        .write("yarn.lock", "# yarn\n")
        .write("Gemfile.lock", "GEM\n")
        .write(".ruby-version", "3.4.1\n")
        .write(".tool-versions", "nodejs 22\n")
        .write(
            "package.json",
            "{ \"scripts\": { \"assets\": \"bundle exec rake assets\", \"test\": \"echo testing\" } }\n",
        )
        .write("bin/rails", "#!/bin/sh\necho rails \"$@\"\n")
        .write("tools/build.sh", "yarn build\n")
        .write("src/lib.rs", "pub fn one() {}\n");
    let rails = repo.path().join("bin/rails");
    std::fs::set_permissions(&rails, std::fs::Permissions::from_mode(0o755)).unwrap();
    repo
}

/// mockci runs steps on the host, so the tools are fakes.
fn fake_tools(repo: &FixtureRepo) -> Simulator {
    let mut sim = simulator(repo);
    for tool in ["cargo", "yarn", "npm", "npx", "corepack", "bundle", "make"] {
        sim.provide_command(tool, &format!("echo \"{tool} $*\"\n"))
            .unwrap();
    }
    sim
}

/// Runs the workflow, changes `path`, and says whether the job ran again.
fn reruns_after_changing(repo: &FixtureRepo, path: &str) -> bool {
    let mut sim = fake_tools(repo);
    let first = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    let before = std::fs::read_to_string(repo.path().join(path)).unwrap();
    repo.write(path, &format!("{before}# changed\n"));
    let changed = repo.commit(&format!("change {path}"));
    tests_ran(&sim.run(WORKFLOW, &push(&changed)).unwrap())
}

const RUBY: &str = "toolchains: [ruby]\n";

#[test]
fn without_the_key_a_job_hashes_every_toolchain() {
    assert!(reruns_after_changing(
        &fixture("", "", "bundle exec rubocop"),
        "yarn.lock"
    ));
}

#[test]
fn a_job_that_states_its_toolchains_hashes_only_theirs() {
    let job = || fixture("", RUBY, "bundle exec rubocop");
    assert!(!reruns_after_changing(&job(), "yarn.lock"));
    assert!(!reruns_after_changing(&job(), "Cargo.lock"));
    assert!(reruns_after_changing(&job(), "Gemfile.lock"));
    assert!(reruns_after_changing(&job(), ".ruby-version"));
}

/// A file that can pin any tool stays in every job.
#[test]
fn a_shared_pin_reruns_a_narrowed_job() {
    assert!(reruns_after_changing(
        &fixture("", RUBY, "bundle exec rubocop"),
        ".tool-versions"
    ));
}

/// The trade-off the key states: `bin/rails assets:precompile` starts `yarn` without any step
/// naming it, so the job skips when `yarn.lock` changes, until `toolchains` lists node.
#[test]
fn a_tool_started_unseen_skips_until_toolchains_lists_it() {
    let command = "bin/rails assets:precompile";
    assert!(!reruns_after_changing(
        &fixture("", RUBY, command),
        "yarn.lock"
    ));
    let both = "toolchains: [ruby, node]\n";
    assert!(reruns_after_changing(
        &fixture("", both, command),
        "yarn.lock"
    ));
}

#[test]
fn another_toolchains_command_in_a_step_adds_it() {
    let job = fixture("", RUBY, "bundle exec rubocop\nyarn build");
    assert!(reruns_after_changing(&job, "yarn.lock"));
    let job = fixture("", "narrow_inputs: true\n", "cargo test");
    assert!(reruns_after_changing(&job, "Cargo.lock"));
}

#[test]
fn a_command_behind_a_wrapper_or_a_path_adds_its_toolchain() {
    for command in [
        "env CI=1 yarn build",
        "nice -n 5 yarn build",
        "npx eslint .",
        "corepack yarn build",
        "sh -c 'yarn build'",
        "out=$(yarn build)",
    ] {
        let job = fixture("", RUBY, command);
        assert!(reruns_after_changing(&job, "yarn.lock"), "{command}");
    }
}

#[test]
fn a_command_in_a_script_the_step_names_adds_its_toolchain() {
    let job = fixture("", RUBY, "sh tools/build.sh");
    assert!(reruns_after_changing(&job, "yarn.lock"));
}

/// `yarn assets` runs the `assets` script, which runs `bundle`.
#[test]
fn a_package_script_the_job_runs_adds_its_toolchain() {
    let job = || fixture("", "toolchains: [node]\n", "yarn assets");
    assert!(reruns_after_changing(&job(), "Gemfile.lock"));
    assert!(!reruns_after_changing(&job(), "Cargo.lock"));
    // A script the job doesn't run adds nothing.
    let other = fixture("", "toolchains: [node]\n", "yarn lint");
    assert!(!reruns_after_changing(&other, "Gemfile.lock"));
}

#[test]
fn a_local_actions_command_adds_its_toolchain() {
    let repo = files();
    repo.write(
        ".github/actions/build/action.yml",
        "name: build\nruns:\n  using: composite\n  steps:\n    - run: yarn build\n      shell: bash\n",
    )
    .write(".cigen/config.yml", "provider: github\n")
    .write(
        ".cigen/workflows/ci/jobs/test.yml",
        "image: ubuntu-latest\ninputs: \"src/**\"\ntoolchains: [ruby]\nsteps:\n  \
         - uses: ./.github/actions/build\n  - run:\n      name: Run tests\n      command: bundle exec rubocop\n",
    )
    .generate();
    assert!(reruns_after_changing(&repo, "yarn.lock"));
}

/// A command word built from parts is one the strict reader refuses: the job always runs.
#[test]
fn a_command_built_from_parts_always_runs() {
    let repo = fixture("", RUBY, "y=yarn\n$y build");
    let mut sim = fake_tools(&repo);
    let commit = repo.commit("initial");
    for _ in 0..2 {
        let run = sim.run(WORKFLOW, &push(&commit)).unwrap();
        assert!(run.job("test").ran(support::skip::TEST_STEP), "{run}");
    }
}

/// The top-level key narrows a job only when cigen knows every program it runs.
#[test]
fn the_top_level_default_narrows_a_job_whose_every_command_is_known() {
    let top = "narrow_inputs: true\n";
    let job = || fixture(top, "", "yarn install\nyarn test");
    assert!(!reruns_after_changing(&job(), "Gemfile.lock"));
    assert!(reruns_after_changing(&job(), "yarn.lock"));
}

#[test]
fn the_top_level_default_leaves_a_job_that_runs_anything_else_alone() {
    let top = "narrow_inputs: true\n";
    for command in [
        "bin/rails test",
        "make test",
        "bundle exec rake test",
        "sh tools/build.sh",
    ] {
        let job = fixture(top, "", command);
        assert!(reruns_after_changing(&job, "Cargo.lock"), "{command}");
    }
    // Until the job says so itself.
    let stated = fixture(top, "narrow_inputs: true\n", "bin/rails test");
    assert!(!reruns_after_changing(&stated, "Cargo.lock"));
    let stated = fixture(top, RUBY, "bin/rails test");
    assert!(!reruns_after_changing(&stated, "Cargo.lock"));
}

/// A local action's steps aren't checked command by command, so the default leaves its job alone.
#[test]
fn the_top_level_default_leaves_a_job_with_a_local_action_alone() {
    let repo = files();
    repo.write(
        ".github/actions/build/action.yml",
        "name: build\nruns:\n  using: composite\n  steps:\n    - run: bin/rails assets\n      shell: bash\n",
    )
    .write(".cigen/config.yml", "provider: github\nnarrow_inputs: true\n")
    .write(
        ".cigen/workflows/ci/jobs/test.yml",
        "image: ubuntu-latest\ninputs: \"src/**\"\nsteps:\n  \
         - uses: ./.github/actions/build\n  - run:\n      name: Run tests\n      command: bundle install\n",
    )
    .generate();
    assert!(reruns_after_changing(&repo, "yarn.lock"));
}

#[test]
fn a_job_opts_out_of_the_top_level_default() {
    let job = fixture(
        "narrow_inputs: true\n",
        "narrow_inputs: false\n",
        "yarn test",
    );
    assert!(reruns_after_changing(&job, "Gemfile.lock"));
}
