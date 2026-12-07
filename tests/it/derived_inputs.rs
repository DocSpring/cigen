//! Inputs cigen derives on top of a job's declared `inputs` (`src/inputs.rs`). Each test changes
//! something the job depends on but doesn't declare, and checks that the job runs again (in
//! mockci) or that its hash changes.

use crate::support;

use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

/// A job that declares `src/**` and runs a script outside it.
fn script_fixture() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "image: rust:latest\ninputs: \"src/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: sh ./scripts/check.sh src\n",
        )
        .write("scripts/check.sh", "echo checking \"$1\"\n")
        .write("src/lib.rs", "pub fn one() {}\n")
        .write("README.md", "# fixture\n")
        .generate();
    repo
}

#[test]
fn changing_a_script_the_job_runs_makes_it_run() {
    let repo = script_fixture();
    let mut sim = simulator(&repo);
    let first = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));

    repo.write("scripts/check.sh", "echo checking harder \"$1\"\n");
    let changed = repo.commit("change the script");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&changed)).unwrap()));
}

#[test]
fn changing_a_command_the_job_uses_makes_it_run() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/commands/check.yml",
            "parameters:\n  dir: { type: string }\nsteps:\n  - name: Run tests\n    run: echo checking << parameters.dir >>\n",
        )
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "image: rust:latest\ninputs: \"src/**\"\nsteps:\n  - check: { dir: src }\n",
        )
        .write("src/lib.rs", "pub fn one() {}\n")
        .generate();
    let mut sim = simulator(&repo);
    let first = repo.commit("initial");
    let run = sim.run(WORKFLOW, &push(&first)).unwrap();
    assert!(tests_ran(&run), "{run}");
    assert!(
        run.to_string().contains("checking src"),
        "the command ran with its parameter: {run}"
    );
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));

    repo.write(
        ".cigen/commands/check.yml",
        "parameters:\n  dir: { type: string }\nsteps:\n  - name: Run tests\n    run: echo checking harder << parameters.dir >>\n",
    )
    .generate();
    let changed = repo.commit("change the command");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&changed)).unwrap()));
}

#[test]
fn changing_a_toolchain_pin_makes_the_job_run() {
    let repo = script_fixture();
    repo.write("rust-toolchain.toml", "[toolchain]\nchannel = \"stable\"\n");
    let mut sim = simulator(&repo);
    let first = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));

    repo.write("rust-toolchain.toml", "[toolchain]\nchannel = \"beta\"\n");
    let pinned = repo.commit("change the toolchain");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&pinned)).unwrap()));

    repo.write(".ruby-version", "3.4.1\n");
    let added = repo.commit("add a ruby pin");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&added)).unwrap()));
}

#[test]
fn lockfiles_and_the_package_manager_pin_are_inputs() {
    let base = [("cigen.yml", COMMANDS), ("src/lib.rs", "pub fn one() {}\n")];
    let with = |extra: (&'static str, &'static str)| {
        let mut files = base.to_vec();
        files.push(extra);
        job_hash(&files)
    };
    let package = |manager: &str| format!("{{\"name\": \"x\", \"packageManager\": \"{manager}\"}}");
    assert_ne!(with(("Cargo.lock", "a")), with(("Cargo.lock", "b")));
    assert_ne!(job_hash(&base), with(("pnpm-lock.yaml", "a")));
    let pnpm9 = package("pnpm@9.0.0");
    let pnpm10 = package("pnpm@10.0.0");
    let mut nine = base.to_vec();
    nine.push(("package.json", &pnpm9));
    let mut ten = base.to_vec();
    ten.push(("package.json", &pnpm10));
    assert_ne!(job_hash(&nine), job_hash(&ten));
}

/// A job that runs `npm run test`: what runs is the `test` script in `package.json`.
#[test]
fn changing_the_package_script_the_job_runs_makes_it_run() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "inputs: \"src/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: npm run test\n",
        )
        .write("package.json", "{\"scripts\": {\"test\": \"node --test\"}}\n")
        .write("web/package.json", "{\"scripts\": {\"test\": \"vitest\"}}\n")
        .write("src/index.js", "export const one = 1;\n")
        .generate();
    let mut sim = simulator(&repo);
    sim.provide_command("npm", "echo \"npm $*\"\n").unwrap();
    let first = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));

    repo.write(
        "package.json",
        "{\"scripts\": {\"test\": \"node --test --bail\"}}\n",
    );
    let root = repo.commit("change the root test script");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&root)).unwrap()));

    // cigen can't tell which package a step's npm runs in, so every package.json counts.
    repo.write(
        "web/package.json",
        "{\"scripts\": {\"test\": \"vitest run\"}}\n",
    );
    let web = repo.commit("change a sub-package's test script");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&web)).unwrap()));
}

#[test]
fn a_file_no_step_names_still_skips() {
    let repo = script_fixture();
    let mut sim = simulator(&repo);
    let first = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));

    repo.write("README.md", "# fixture, edited\n");
    let docs = repo.commit("edit the readme");
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&docs)).unwrap()));
}

/// `cigen hash --job test` in a repository holding `files`.
fn job_hash(files: &[(&str, &str)]) -> String {
    let repo = FixtureRepo::new();
    for (path, contents) in files {
        repo.write(path, contents);
    }
    repo.commit("initial");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

const COMMANDS: &str = r#"provider: circleci
commands:
  outer:
    steps:
      - inner
  inner:
    steps:
      - run: echo inner
  unused:
    steps:
      - run: echo unused
services:
  db:
    image: postgres:16
  cache:
    image: redis:7
workflows:
  ci:
    jobs:
      test:
        services: [db]
        inputs: ["src/**"]
        steps:
          - outer
"#;

fn hash_with(config: &str) -> String {
    job_hash(&[("cigen.yml", config), ("src/lib.rs", "pub fn one() {}\n")])
}

#[test]
fn commands_the_job_uses_are_inputs_at_any_depth() {
    let base = hash_with(COMMANDS);
    assert_ne!(
        base,
        hash_with(&COMMANDS.replace("echo inner", "echo changed")),
        "a command used through another command"
    );
    assert_eq!(
        base,
        hash_with(&COMMANDS.replace("echo unused", "echo changed")),
        "a command the job doesn't use"
    );
}

#[test]
fn services_the_job_names_are_inputs() {
    let base = hash_with(COMMANDS);
    assert_ne!(
        base,
        hash_with(&COMMANDS.replace("postgres:16", "postgres:17"))
    );
    assert_eq!(base, hash_with(&COMMANDS.replace("redis:7", "redis:8")));
}

#[test]
fn top_level_provider_blocks_are_inputs() {
    let base = hash_with(COMMANDS);
    let with_block = format!("{COMMANDS}circleci:\n  setup: true\n");
    assert_ne!(base, hash_with(&with_block));
}

#[test]
fn local_actions_are_inputs() {
    let config = "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        inputs: [\"src/**\"]\n        steps:\n          - uses: ./.github/actions/check\n";
    let hash = |script: &str| {
        job_hash(&[
            ("cigen.yml", config),
            ("src/lib.rs", "pub fn one() {}\n"),
            (
                ".github/actions/check/action.yml",
                "runs:\n  using: composite\n",
            ),
            (".github/actions/check/run.sh", script),
        ])
    };
    assert_ne!(hash("echo one\n"), hash("echo two\n"));
}

#[test]
fn changing_a_job_this_job_needs_makes_it_run() {
    // `test` uses what `build` makes. Its own inputs don't change, but `build`'s do.
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/build.yml",
            "image: rust:latest\ninputs: \"build/**\"\nsteps:\n  - name: Build\n    run: cat build/version\n",
        )
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "image: rust:latest\nneeds: [build]\ninputs: \"src/**\"\nsteps:\n  - name: Run tests\n    run: echo testing\n",
        )
        .write("build/version", "1\n")
        .write("src/lib.rs", "pub fn one() {}\n")
        .generate();
    let mut sim = simulator(&repo);
    let first = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));

    repo.write("build/version", "2\n");
    let changed = repo.commit("change what build makes");
    let run = sim.run(WORKFLOW, &push(&changed)).unwrap();
    assert!(run.job("build").ran("Build"), "{run}");
    assert!(
        tests_ran(&run),
        "a job that needs a changed job runs: {run}"
    );
}

/// `test` needs `check`, which needs `build`; `lint` is unrelated. Each declares its own inputs.
fn chain(build: &str, lint: &str) -> String {
    let config = "provider: github\nworkflows:\n  ci:\n    jobs:\n      build:\n        inputs: \"build/**\"\n        steps: [{ run: make }]\n      check:\n        needs: [build]\n        inputs: \"check/**\"\n        steps: [{ run: make check }]\n      lint:\n        inputs: \"lint/**\"\n        steps: [{ run: make lint }]\n      test:\n        needs: [check]\n        inputs: \"src/**\"\n        steps: [{ run: make test }]\n";
    job_hash(&[
        ("cigen.yml", config),
        ("build/version", build),
        ("check/rules", "strict\n"),
        ("lint/rules", lint),
        ("src/lib.rs", "pub fn one() {}\n"),
    ])
}

#[test]
fn a_job_hash_covers_the_jobs_it_needs_transitively_and_no_others() {
    let base = chain("1\n", "a\n");
    assert_ne!(base, chain("2\n", "a\n"), "a change two jobs upstream");
    assert_eq!(
        base,
        chain("1\n", "b\n"),
        "a change to a job it doesn't need"
    );
}
