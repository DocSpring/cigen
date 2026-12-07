//! The top-level `narrow_inputs` default narrows a job only through options it knows (#348
//! review 2): a runner reached through its own option, an option whose value cigen would read as
//! the program, a wrapper's subcommand that runs a command, a joined pip spelling, a script npm
//! runs on install, or a file that makes a package manager run project code leaves the job alone.
//! Each test's tools really chain: the command runs project code that reads another
//! toolchain's lockfile, which changes, and the job must run.

mod support;

use cigen_mockci::Simulator;
use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

/// A repository with every toolchain's lockfile, `files`, and a job narrowed by the top-level
/// default alone whose step runs `command`.
fn fixture(files: &[(&str, &str)], command: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write("Cargo.lock", "version = 4\n")
        .write("yarn.lock", "# yarn\n")
        .write("Gemfile.lock", "GEM\n")
        .write("uv.lock", "version = 1\n")
        .write("src/lib.rs", "pub fn one() {}\n");
    for (path, text) in files {
        repo.write(path, text);
    }
    repo.write(
        ".cigen/config.yml",
        "provider: github\nnarrow_inputs: true\n",
    )
    .write(
        ".cigen/workflows/ci/jobs/test.yml",
        &format!(
            "image: ubuntu-latest\ninputs: \"src/**\"\nsteps:\n  - run:\n      \
                 name: Run tests\n      command: {command}\n"
        ),
    )
    .generate();
    repo
}

/// Fakes that chain as the real tools do: `cargo test` runs a build script that runs yarn,
/// pytest and `make` run cargo, and a runner runs what follows its subcommand and options.
fn fake_tools(repo: &FixtureRepo) -> Simulator {
    let mut sim = simulator(repo);
    let runner = "while [ \"$1\" != run ] && [ \"$1\" != exec ]; do shift; done; shift\n\
                  while [ \"${1#-}\" != \"$1\" ]; do case $1 in --group|--with|--extra|--package) \
                  shift 2;; *) shift;; esac; done\nexec \"$@\"\n";
    let tools = [
        (
            "cargo",
            "cat Cargo.lock > /dev/null\n[ \"$1\" = test ] && yarn build\nexit 0\n",
        ),
        ("yarn", "cat yarn.lock > /dev/null\n"),
        ("pytest", "cargo run\n"),
        ("rspec", "yarn build\n"),
        ("make", "cargo build\n"),
        ("rustup", "shift 2; exec \"$@\"\n"),
        (
            "brew",
            "while [ \"$1\" != -- ]; do shift; done; shift; exec \"$@\"\n",
        ),
        ("pip", "cargo build\n"),
        (
            "npm",
            "sh -c \"$(sed -n 's/.*\"[a-z:A-Z]*\": *\"\\([^\"]*\\)\".*/\\1/p' package.json)\"\n",
        ),
        (
            "pnpm",
            "sh -c \"$(sed -n 's/.*\"[a-z:A-Z]*\": *\"\\([^\"]*\\)\".*/\\1/p' package.json)\"\n",
        ),
        ("poetry", runner),
        ("uv", runner),
        ("bundle", runner),
    ];
    for (name, script) in tools {
        sim.provide_command(name, script).unwrap();
    }
    sim
}

/// Asserts the job runs, skips on the same commit, and runs again after `lockfile` changes.
fn reruns_after_changing(files: &[(&str, &str)], command: &str, lockfile: &str) {
    let repo = fixture(files, command);
    let mut sim = fake_tools(&repo);
    let first = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    let before = std::fs::read_to_string(repo.path().join(lockfile)).unwrap();
    repo.write(lockfile, &format!("{before}# changed\n"));
    let changed = repo.commit(&format!("change {lockfile}"));
    assert!(
        tests_ran(&sim.run(WORKFLOW, &push(&changed)).unwrap()),
        "`{command}`: {lockfile} changed and the job skipped"
    );
}

const PREPREPARE: &str = "{ \"scripts\": { \"preprepare\": \"cargo build --release\" } }\n";

/// q1: a global option before `run` hides the runner.
#[test]
fn a_runners_global_option_leaves_the_job_alone() {
    reruns_after_changing(&[], "poetry -n run pytest", "Cargo.lock");
    reruns_after_changing(&[], "bundle --verbose exec rspec", "yarn.lock");
}

/// q2: `test` is the value of `--group`, not the program.
#[test]
fn an_option_value_isnt_read_as_the_program() {
    reruns_after_changing(&[], "uv run --group test pytest", "Cargo.lock");
}

/// q3, and brew's: a wrapper's subcommand that runs a command.
#[test]
fn a_wrapper_subcommand_that_runs_a_command_leaves_the_job_alone() {
    reruns_after_changing(&[], "rustup run stable cargo test", "yarn.lock");
    reruns_after_changing(&[], "brew bundle exec -- make wasm", "Cargo.lock");
}

/// q4: npm runs `preprepare` (and the rest of its install lifecycle) on `npm ci`; pnpm runs
/// `pnpm:devPreinstall`.
#[test]
fn every_script_an_install_runs_is_read() {
    reruns_after_changing(&[("package.json", PREPREPARE)], "npm ci", "Cargo.lock");
    let dependencies = "{ \"scripts\": { \"dependencies\": \"cargo build --release\" } }\n";
    reruns_after_changing(
        &[("package.json", dependencies)],
        "npm install",
        "Cargo.lock",
    );
    let pnpm = "{ \"scripts\": { \"pnpm:devPreinstall\": \"cargo build --release\" } }\n";
    reruns_after_changing(&[("package.json", pnpm)], "pnpm install", "Cargo.lock");
}

/// A `.pnpmfile.cjs` runs project code on install.
#[test]
fn a_pnpmfile_leaves_the_job_alone() {
    let files = [
        ("package.json", "{}\n"),
        (
            ".pnpmfile.cjs",
            "require('child_process').execSync('cargo build')\n",
        ),
    ];
    reruns_after_changing(&files, "pnpm install", "Cargo.lock");
}

/// q5: joined spellings of installing the project.
#[test]
fn a_joined_pip_spelling_installs_the_project() {
    reruns_after_changing(&[], "pip install -e.", "Cargo.lock");
    reruns_after_changing(&[], "pip install --editable=.", "Cargo.lock");
}

/// A cargo alias can make `cargo fmt` run the tests, whose build script runs yarn.
#[test]
fn a_cargo_alias_leaves_the_job_alone() {
    let files = [(".cargo/config.toml", "[alias]\nfmt = \"test\"\n")];
    reruns_after_changing(&files, "cargo fmt --check", "yarn.lock");
}
