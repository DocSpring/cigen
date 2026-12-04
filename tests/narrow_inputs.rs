//! `narrow_inputs`: by default every job gets every toolchain's pins and lockfiles, modules or
//! not. A narrowed job gets only the families of its modules and of the commands it visibly
//! runs, and every family when it runs something cigen can't see into. Each scenario runs the
//! generated workflow in mockci, changes one toolchain file, and checks whether the job reruns.

mod support;

use cigen_mockci::Simulator;
use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

/// A repository whose `test` job uses the rust module and runs `command`.
fn fixture(top: &str, job: &str, command: &str) -> FixtureRepo {
    fixture_with_steps(
        top,
        &format!("{job}steps:\n  - run:\n      name: Run tests\n      command: {command}\n"),
    )
}

/// A repository whose `test` job uses the rust module, with `rest` after its `inputs:`.
fn fixture_with_steps(top: &str, rest: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &format!("provider: github\n{top}"))
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!("modules: [rust]\ninputs: \"src/**\"\n{rest}"),
        )
        .write("Cargo.toml", "[package]\nname = \"fixture\"\n")
        .write("Cargo.lock", "version = 4\n")
        .write("yarn.lock", "# yarn\n")
        .write("Gemfile.lock", "GEM\n")
        .write(".nvmrc", "22\n")
        .write(".tool-versions", "nodejs 22\n")
        .write("src/lib.rs", "pub fn one() {}\n")
        .generate();
    repo
}

/// Runs the workflow, adds a comment to `path`, and says whether the job ran again.
fn reruns_after_changing(repo: &FixtureRepo, path: &str) -> bool {
    let before = std::fs::read_to_string(repo.path().join(path)).unwrap_or_default();
    reruns_after_writing(repo, path, &format!("{before}# changed\n"))
}

/// Runs the workflow, writes `contents` to `path`, and says whether the job ran again.
fn reruns_after_writing(repo: &FixtureRepo, path: &str, contents: &str) -> bool {
    let mut sim = fake_tools(repo);
    let first = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    repo.write(path, contents);
    let changed = repo.commit(&format!("change {path}"));
    tests_ran(&sim.run(WORKFLOW, &push(&changed)).unwrap())
}

/// mockci runs steps on the host, so the tools are fakes.
fn fake_tools(repo: &FixtureRepo) -> Simulator {
    let mut sim = simulator(repo);
    sim.stub_action("Swatinem/rust-cache", []);
    for tool in ["rustup", "cargo", "node", "make", "pnpm", "bundle"] {
        sim.provide_command(tool, &format!("echo \"{tool} $*\"\n"))
            .unwrap();
    }
    sim
}

#[test]
fn by_default_a_module_does_not_narrow_a_job() {
    let repo = fixture("", "", "cargo test");
    assert!(reruns_after_changing(&repo, "yarn.lock"));
}

#[test]
fn a_narrowed_job_gets_its_modules_toolchains_and_the_shared_pins() {
    let narrowed = || fixture("narrow_inputs: true\n", "", "cargo test");
    assert!(!reruns_after_changing(&narrowed(), "yarn.lock"));
    assert!(!reruns_after_changing(&narrowed(), "Gemfile.lock"));
    assert!(reruns_after_changing(&narrowed(), "Cargo.lock"));
    assert!(reruns_after_changing(&narrowed(), ".tool-versions"));
}

#[test]
fn a_narrowed_job_gets_the_toolchains_it_visibly_runs() {
    let repo = fixture("narrow_inputs: true\n", "", "cargo test && node -e 1");
    assert!(reruns_after_changing(&repo, ".nvmrc"));

    let repo = fixture("narrow_inputs: true\n", "", "sh scripts/check.sh");
    repo.write("scripts/check.sh", "#!/bin/sh\n. scripts/more.sh\n")
        .write("scripts/more.sh", "bundle exec rake\n");
    assert!(reruns_after_changing(&repo, "Gemfile.lock"));
    assert!(reruns_after_changing(&repo, "scripts/more.sh"));
}

#[test]
fn package_scripts_count_as_commands() {
    let repo = fixture("narrow_inputs: true\n", "", "pnpm build");
    repo.write(
        "package.json",
        "{\"scripts\": {\"build\": \"bundle exec jekyll build\"}}\n",
    );
    assert!(reruns_after_changing(&repo, "Gemfile.lock"));
    // The scripts decided which toolchains the job uses, so changing them reruns it.
    assert!(reruns_after_writing(
        &repo,
        "package.json",
        "{\"scripts\": {\"build\": \"bundle exec jekyll build --verbose\"}}\n",
    ));
}

#[test]
fn anything_cigen_cannot_see_into_gets_every_toolchain() {
    let repo = fixture("narrow_inputs: true\n", "", "make test");
    assert!(reruns_after_changing(&repo, "yarn.lock"));
}

#[test]
fn a_job_can_opt_out_of_a_narrowed_config() {
    let repo = fixture(
        "narrow_inputs: true\n",
        "narrow_inputs: false\n",
        "cargo test",
    );
    assert!(reruns_after_changing(&repo, "yarn.lock"));
}

#[test]
fn a_job_can_narrow_itself() {
    let repo = fixture("", "narrow_inputs: true\n", "cargo test");
    assert!(!reruns_after_changing(&repo, "yarn.lock"));
}

/// The same script in two places: the root's runs nothing, `web`'s runs Bundler.
fn two_checks(repo: &FixtureRepo) {
    repo.write("check.sh", "echo fine\n")
        .write("web/check.sh", "bundle exec rake\n");
}

#[test]
fn scripts_resolve_in_the_steps_working_directory() {
    let repo = fixture_with_steps(
        "narrow_inputs: true\n",
        "steps:\n  - name: Run tests\n    working-directory: web\n    run: sh check.sh\n",
    );
    two_checks(&repo);
    assert!(reruns_after_changing(&repo, "Gemfile.lock"));

    let repo = fixture("narrow_inputs: true\n", "", "cd web && sh check.sh");
    two_checks(&repo);
    assert!(reruns_after_changing(&repo, "Gemfile.lock"));
    assert!(reruns_after_changing(&repo, "web/check.sh"));
}

#[test]
fn every_packages_scripts_count_as_commands() {
    let repo = fixture("narrow_inputs: true\n", "", "cd web && pnpm build");
    repo.write(
        "package.json",
        "{\"scripts\": {\"build\": \"echo root\"}}\n",
    )
    .write(
        "web/package.json",
        "{\"scripts\": {\"build\": \"bundle exec jekyll build\"}}\n",
    );
    assert!(reruns_after_changing(&repo, "Gemfile.lock"));
    assert!(reruns_after_writing(
        &repo,
        "web/package.json",
        "{\"scripts\": {\"build\": \"bundle exec jekyll build --verbose\"}}\n",
    ));
}

/// The job's hash, before and after `path` changes.
fn hash_changes_after_changing(repo: &FixtureRepo, path: &str) -> bool {
    let hash = || {
        let output = support::cigen()
            .current_dir(repo.path())
            .args(["hash", "--job", "test", "--config", ".cigen"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let before = hash();
    let contents = std::fs::read_to_string(repo.path().join(path)).unwrap();
    repo.write(path, &format!("{contents}# changed\n"));
    before != hash()
}

#[test]
fn a_step_in_another_shell_is_opaque() {
    let repo = fixture_with_steps(
        "narrow_inputs: true\n",
        "steps:\n  - name: Run tests\n    shell: python {0}\n    run: print('hi')\n",
    );
    assert!(hash_changes_after_changing(&repo, "yarn.lock"));

    let repo = fixture_with_steps(
        "narrow_inputs: true\n",
        "github:\n  defaults:\n    run:\n      shell: pwsh\nsteps:\n  - run: echo hi\n",
    );
    assert!(hash_changes_after_changing(&repo, "yarn.lock"));

    // A POSIX shell is read as usual.
    let repo = fixture_with_steps(
        "narrow_inputs: true\n",
        "steps:\n  - name: Run tests\n    shell: bash\n    run: cargo test\n",
    );
    assert!(!hash_changes_after_changing(&repo, "yarn.lock"));
}
