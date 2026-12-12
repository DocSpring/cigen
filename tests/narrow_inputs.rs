//! `toolchains` (#338): by default a job hashes every toolchain's lockfiles and pins. A job that
//! lists its toolchains hashes only theirs, its modules', and those of every toolchain whose
//! command its steps name. Each scenario runs the generated workflow in mockci, changes
//! one toolchain's file, and checks whether the job runs again: one test per way a narrowed job
//! could skip wrongly, the accepted one included.

mod support;

use cigen_mockci::Simulator;
use std::os::unix::fs::PermissionsExt;
use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

/// A repository with every toolchain's files, whose `test` job has `job` (config text) and runs
/// `command`.
fn fixture(job: &str, command: &str) -> FixtureRepo {
    let repo = files();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!(
                "image: ubuntu-latest\ninputs: \"src/**\"\n{job}steps:\n  - run:\n      \
                 name: Run tests\n      command: |\n        {}\n",
                command.replace('\n', "\n        ")
            ),
        )
        .generate_unless_refused();
    repo
}

fn files() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write("Cargo.lock", "version = 4\n")
        .write("yarn.lock", "# yarn\n")
        .write("Gemfile.lock", "GEM\n")
        .write(".ruby-version", "3.4.1\n")
        .write(".tool-versions", "nodejs 22\n")
        .write(".nvmrc", "22\n")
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
    let before = std::fs::read_to_string(repo.path().join(path)).unwrap();
    reruns_after_writing(repo, path, &format!("{before}# changed\n"))
}

/// Runs the workflow, writes `text` to `path`, and says whether the job ran again.
fn reruns_after_writing(repo: &FixtureRepo, path: &str, text: &str) -> bool {
    let mut sim = fake_tools(repo);
    let first = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    repo.write(path, text);
    let changed = repo.commit(&format!("change {path}"));
    tests_ran(&sim.run(WORKFLOW, &push(&changed)).unwrap())
}

const RUBY: &str = "toolchains: [ruby]\n";

#[test]
fn without_the_key_a_job_hashes_every_toolchain() {
    assert!(reruns_after_changing(
        &fixture("", "bundle exec rubocop"),
        "yarn.lock"
    ));
}

#[test]
fn a_job_that_states_its_toolchains_hashes_only_theirs() {
    let job = || fixture(RUBY, "bundle exec rubocop");
    assert!(!reruns_after_changing(&job(), "yarn.lock"));
    assert!(!reruns_after_changing(&job(), "Cargo.lock"));
    assert!(reruns_after_changing(&job(), "Gemfile.lock"));
    assert!(reruns_after_changing(&job(), ".ruby-version"));
}

/// A file that can pin any tool counts in a narrowed job by the tools it may use (#555): a Ruby
/// pin there reruns a Ruby job, another toolchain's doesn't.
#[test]
fn a_shared_pin_reruns_a_narrowed_job_by_its_tools() {
    let job = || fixture(RUBY, "bundle exec rubocop");
    assert!(reruns_after_writing(
        &job(),
        ".tool-versions",
        "nodejs 22\nruby 3.4.1\n"
    ));
    assert!(!reruns_after_writing(
        &job(),
        ".tool-versions",
        "nodejs 24\n"
    ));
}

/// The trade-off the key states: `bin/rails assets:precompile` starts `yarn` without any step
/// naming it, so the job skips when `yarn.lock` changes, until `toolchains` lists node.
#[test]
fn a_tool_started_unseen_skips_until_toolchains_lists_it() {
    let command = "bin/rails assets:precompile";
    assert!(!reruns_after_changing(&fixture(RUBY, command), "yarn.lock"));
    let both = "toolchains: [ruby, node]\n";
    assert!(reruns_after_changing(&fixture(both, command), "yarn.lock"));
}

#[test]
fn another_toolchains_command_in_a_step_adds_it() {
    let job = fixture(RUBY, "bundle exec rubocop\nyarn build");
    assert!(reruns_after_changing(&job, "yarn.lock"));
    let job = fixture(RUBY, "cargo test");
    assert!(reruns_after_changing(&job, "Cargo.lock"));
}

#[test]
fn a_command_behind_a_wrapper_or_a_path_adds_its_toolchain() {
    for command in [
        "env CI=1 yarn build",
        "nice -n 5 yarn build",
        // Pinned, so it fetches nothing the hash doesn't hold (#715).
        "npx eslint@9.1.0 .",
        "corepack yarn build",
        "sh -c 'yarn build'",
        "out=$(yarn build)",
    ] {
        let job = fixture(RUBY, command);
        assert!(reruns_after_changing(&job, "yarn.lock"), "{command}");
    }
}

#[test]
fn a_command_in_a_script_the_step_names_adds_its_toolchain() {
    let job = fixture(RUBY, "sh tools/build.sh");
    assert!(reruns_after_changing(&job, "yarn.lock"));
}

/// `yarn assets` runs the `assets` script, which runs `bundle`.
#[test]
fn a_package_script_the_job_runs_adds_its_toolchain() {
    let job = || fixture("toolchains: [node]\n", "yarn assets");
    assert!(reruns_after_changing(&job(), "Gemfile.lock"));
    assert!(!reruns_after_changing(&job(), "Cargo.lock"));
    // A script the job doesn't run adds nothing.
    let other = fixture("toolchains: [node]\n", "yarn lint");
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

/// A command word built from parts is one the strict reader refuses: `generate` fails
/// (`strict_inputs`), so the job can't skip.
#[test]
fn a_command_built_from_parts_always_runs() {
    let repo = fixture(RUBY, "y=yarn\n$y build");
    let error = repo.try_generate().unwrap_err();
    assert!(error.contains(support::REFUSED), "{error}");
    assert!(!repo.path().join(WORKFLOW).exists());
}

/// Every `package.json`, its `packageManager` and `.nvmrc` are node's: a job that lists node
/// reruns when one changes, and a job whose list leaves node out doesn't.
#[test]
fn node_files_follow_the_node_toolchain() {
    const PACKAGE: &str = "{ \"scripts\": { \"assets\": \"bundle exec rake assets\", \"test\": \"echo testing\" } }\n";
    let changes = [
        (".nvmrc", "24\n".to_string()),
        ("package.json", PACKAGE.replace("testing", "tests")),
        (
            "package.json",
            PACKAGE.replacen('{', "{ \"packageManager\": \"yarn@4.0.0\",", 1),
        ),
    ];
    for (path, text) in &changes {
        let node = fixture("toolchains: [node]\n", "npm test");
        assert!(reruns_after_writing(&node, path, text), "{path}: {text}");
        let ruby = fixture(RUBY, "bundle exec rubocop");
        assert!(!reruns_after_writing(&ruby, path, text), "{path}: {text}");
    }
}

/// A lockfile the job's `inputs` name is hashed whatever the list says.
#[test]
fn an_input_keeps_another_toolchains_lockfile() {
    let repo = files();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "image: ubuntu-latest\ninputs: [\"src/**\", yarn.lock]\ntoolchains: [ruby]\nsteps:\n  \
             - run:\n      name: Run tests\n      command: bundle exec rubocop\n",
        )
        .generate();
    assert!(reruns_after_changing(&repo, "yarn.lock"));
    assert!(!reruns_after_changing(&repo, "Cargo.lock"));
}
