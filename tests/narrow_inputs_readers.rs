//! What a narrowed job's steps are read for, beyond shell text: default working directories,
//! runners, CircleCI steps and GitHub actions, and the pins a toolchain finds where it runs.
//! Each test checks whether changing one file changes the job's hash.

mod support;

use support::fixture_repo::FixtureRepo;

/// A narrowed `test` job with `job` as its definition, beside files that every toolchain
/// family reads.
fn repo(provider: &str, job: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!("provider: {provider}\nnarrow_inputs: true\n"),
    )
    .write(".cigen/workflows/ci/jobs/test.yml", job)
    .write("Cargo.lock", "version = 4\n")
    .write("yarn.lock", "# yarn\n")
    .write("Gemfile.lock", "GEM\n")
    .write(".nvmrc", "22\n")
    .write("check.sh", "echo fine\n")
    .write("web/check.sh", "bundle exec rake\n");
    repo
}

fn changes(repo: &FixtureRepo, path: &str) -> bool {
    repo.hash_changes_after_changing("test", path)
}

#[test]
fn the_default_working_directory_is_where_scripts_resolve() {
    let job = "github:\n  defaults:\n    run:\n      working-directory: web\nsteps:\n  - run: sh check.sh\n";
    assert!(changes(&repo("github", job), "Gemfile.lock"));
    // Without it, the root's script runs, which uses no toolchain.
    assert!(!changes(
        &repo("github", "steps:\n  - run: sh check.sh\n"),
        "Gemfile.lock"
    ));
}

#[test]
fn windows_runners_and_runners_from_expressions_are_opaque() {
    for job in [
        "image: windows-latest\nsteps:\n  - run: cargo test\n",
        "github:\n  runs-on: ${{ matrix.os }}\nsteps:\n  - run: cargo test\n",
    ] {
        assert!(changes(&repo("github", job), "yarn.lock"), "{job}");
    }
    assert!(!changes(
        &repo(
            "github",
            "image: macos-latest\nsteps:\n  - run: cargo test\n"
        ),
        "yarn.lock"
    ));
}

#[test]
fn circleci_orb_and_unknown_named_steps_are_opaque() {
    for step in [
        "node/install",
        "some_command",
        "node/install: { node-version: '22' }",
    ] {
        let job = format!("steps:\n  - checkout\n  - {step}\n  - run: cargo test\n");
        assert!(changes(&repo("circleci", &job), "yarn.lock"), "{step}");
    }
    let job = "steps:\n  - checkout\n  - store_test_results: { path: out }\n  - run: cargo test\n";
    assert!(!changes(&repo("circleci", job), "yarn.lock"));
}

#[test]
fn a_circleci_working_directory_is_the_checkout() {
    // CircleCI checks out into the job's `working_directory`, so commands start in the root.
    let job = "circleci:\n  working_directory: ~/app\nsteps:\n  - checkout\n  - run: sh check.sh\n";
    assert!(!changes(&repo("circleci", job), "Gemfile.lock"));
    let job = "circleci:\n  working_directory: ~/app\nsteps:\n  - checkout\n  - run: { command: sh check.sh, working_directory: web }\n";
    assert!(changes(&repo("circleci", job), "Gemfile.lock"));
}

#[test]
fn known_actions_by_name_and_local_composite_actions_by_their_steps() {
    let with = |uses: &str| format!("steps:\n  - uses: {uses}\n  - run: cargo test\n");
    assert!(!changes(
        &repo("github", &with("actions/checkout@v4")),
        "yarn.lock"
    ));
    assert!(changes(
        &repo("github", &with("actions/setup-node@v4")),
        ".nvmrc"
    ));
    assert!(!changes(
        &repo("github", &with("actions/setup-node@v4")),
        "Gemfile.lock"
    ));
    assert!(changes(
        &repo("github", &with("someone/anything@v1")),
        "yarn.lock"
    ));

    let local = |action: &str| {
        let repo = repo("github", &with("./.github/actions/setup"));
        repo.write(".github/actions/setup/action.yml", action);
        repo
    };
    let composite = |step: &str| format!("runs:\n  using: composite\n  steps:\n    - {step}\n");
    let repo = local(&composite("run: bundle exec rake\n      shell: bash"));
    assert!(changes(&repo, "Gemfile.lock"));
    assert!(!changes(&repo, "yarn.lock"));
    assert!(changes(
        &local(&composite("uses: someone/anything@v1")),
        "yarn.lock"
    ));
    assert!(changes(
        &local("runs:\n  using: node20\n  main: index.js\n"),
        "yarn.lock"
    ));
}

#[test]
fn a_toolchain_reads_its_pins_where_it_runs_and_above() {
    let repo = repo("github", "steps:\n  - run: cd web/app && pnpm install\n");
    repo.write("web/app/pnpm-lock.yaml", "lockfileVersion: '9.0'\n")
        .write("web/.nvmrc", "22\n")
        .write("web/app/mise.toml", "[tools]\n")
        .write("api/pnpm-lock.yaml", "lockfileVersion: '9.0'\n");
    assert!(changes(&repo, "web/app/pnpm-lock.yaml"));
    assert!(changes(&repo, "web/.nvmrc"));
    assert!(changes(&repo, "web/app/mise.toml"));
    assert!(!changes(&repo, "api/pnpm-lock.yaml"));
}

#[test]
fn more_pins_and_lockfiles_count() {
    for (command, file) in [
        ("go test ./...", "go.mod"),
        ("terraform validate", ".terraform.lock.hcl"),
        ("yarn install", ".yarnrc.yml"),
        ("gradle test", "gradle/wrapper/gradle-wrapper.properties"),
        ("cargo test", ".config/mise.toml"),
        ("cargo test", "mise.local.toml"),
    ] {
        let repo = repo("github", &format!("steps:\n  - run: {command}\n"));
        repo.write(file, "# pin\n");
        assert!(changes(&repo, file), "{command}: {file}");
    }
}

#[test]
fn toolchains_adds_a_family_cigen_cannot_see_the_job_run() {
    let job = "steps:\n  - run: bundle exec rake assets\n";
    assert!(!changes(&repo("github", job), "yarn.lock"));
    let job = "toolchains: [node]\nsteps:\n  - run: bundle exec rake assets\n";
    assert!(changes(&repo("github", job), "yarn.lock"));

    let repo = repo("github", "toolchains: [nod]\nsteps:\n  - run: cargo test\n");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--config", ".cigen"])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stderr}");
    assert!(
        stderr.contains("toolchain `nod`") && stderr.contains("did you mean `node`?"),
        "{stderr}"
    );
}

#[test]
fn a_narrowed_job_gets_package_json_only_with_node() {
    let rust = repo("github", "steps:\n  - run: cargo test\n");
    rust.write(
        "web/package.json",
        "{\"scripts\": {\"test\": \"vitest\"}}\n",
    );
    assert!(!changes(&rust, "web/package.json"));
    let node = repo("github", "steps:\n  - run: node --test\n");
    node.write(
        "web/package.json",
        "{\"scripts\": {\"test\": \"vitest\"}}\n",
    );
    assert!(changes(&node, "web/package.json"));
}
