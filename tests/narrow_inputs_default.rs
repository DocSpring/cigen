//! The top-level `narrow_inputs: true` (#338, first review of #348): a default nobody stated
//! for one job narrows it only when cigen knows every command it runs, package scripts
//! included. Each row changes a lockfile the job would drop and asserts its hash moves (so it
//! runs); the controls assert a job of known commands still narrows.

mod support;

use support::fixture_repo::FixtureRepo;

const PACKAGE: &str = r#"{ "scripts": {
  "lint": "eslint .",
  "check": "yarn lint && tsc --noEmit",
  "wasm": "make wasm",
  "native": "sh tools/native.sh",
  "build": "tsc",
  "prebuild": "bundle exec rake js:routes",
  "docs": "echo docs",
  "site": "echo site",
  "postsite": "cargo run --bin docs"
} }
"#;

/// A repository with every toolchain's files and one job, `test`, that runs `steps` (YAML list
/// items) under the top-level default.
fn repo(job: &str, steps: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nnarrow_inputs: true\n",
    )
    .write(
        ".cigen/workflows/ci/jobs/test.yml",
        &format!("image: ubuntu-latest\ninputs: \"src/**\"\n{job}steps:\n{steps}"),
    )
    .write("Cargo.lock", "version = 4\n")
    .write("yarn.lock", "# yarn\n")
    .write("Gemfile.lock", "GEM\n")
    .write("go.sum", "\n")
    .write("mise.toml", "[tools]\n")
    .write("package.json", PACKAGE)
    .write(
        "web/package.json",
        "{ \"scripts\": { \"build\": \"cargo build --release\" } }\n",
    )
    .write("tools/native.sh", "cargo build\n")
    .write("bin/rails", "#!/bin/sh\n")
    .write("notes.txt", "one\n")
    .write("src/lib.rs", "pub fn one() {}\n");
    repo.commit("initial");
    repo
}

fn run(command: &str) -> String {
    format!("  - run: |\n      {}\n", command.replace('\n', "\n      "))
}

fn hash(repo: &FixtureRepo) -> String {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test", "--config", ".cigen"])
        .output()
        .unwrap();
    format!(
        "{} {}",
        output.status.success(),
        String::from_utf8_lossy(&output.stdout)
    )
}

/// Whether changing `path` moves the job's hash.
fn moves(repo: &FixtureRepo, path: &str) -> bool {
    let before = hash(repo);
    let text = std::fs::read_to_string(repo.path().join(path)).unwrap();
    repo.write(path, &format!("{text}\n"));
    repo.commit(&format!("change {path}"));
    hash(repo) != before
}

const LOCKFILES: &[&str] = &["Cargo.lock", "yarn.lock", "Gemfile.lock", "go.sum"];

/// A job the default leaves alone keeps every toolchain's lockfile.
fn left_alone(job: &str, steps: &str) {
    for path in LOCKFILES {
        assert!(moves(&repo(job, steps), path), "{path} after:\n{steps}");
    }
}

#[test]
fn a_package_script_is_read_like_a_step() {
    for command in [
        "yarn wasm",
        "yarn run wasm",
        "npm run wasm",
        "pnpm wasm",
        "yarn native",
        "npm run build",
        "yarn site",
        "yarn missing",
        "yarn eslint .",
        "cd web && npm run build",
        "cd web\nnpm run build",
        "npm --prefix web run build",
        "pnpm --filter web exec make x",
        "pnpm -r build",
        "yarn workspaces foreach run build",
        "npm x eslint",
        "bun tools/x.ts",
    ] {
        left_alone("", &run(command));
    }
    left_alone("", "  - run: npm run docs\n    working-directory: web\n");
}

#[test]
fn an_install_reads_every_packages_install_scripts() {
    let steps = run("yarn install --immutable");
    // No install script anywhere: the job narrows to node.
    assert!(!moves(&repo("", &steps), "Gemfile.lock"));
    assert!(moves(&repo("", &steps), "yarn.lock"));
    for (path, script) in [
        ("package.json", "postinstall"),
        ("web/package.json", "prepare"),
    ] {
        let repo = repo("", &steps);
        repo.write(
            path,
            &format!("{{ \"scripts\": {{ \"{script}\": \"make native\" }} }}\n"),
        );
        repo.commit("an install script");
        assert!(moves(&repo, "Gemfile.lock"), "{path} {script}");
    }
    // The node module's own install is one too.
    let module = repo("modules: [node]\n", &run("echo done"));
    module.write("package.json", "{ \"packageManager\": \"yarn@4.5.0\", \"scripts\": { \"postinstall\": \"make native\" } }\n");
    module.write(".nvmrc", "22\n");
    module.commit("an install script");
    assert!(moves(&module, "Gemfile.lock"));
}

#[test]
fn a_program_the_project_chooses_is_never_known() {
    for command in [
        "ruby bin/rails assets:precompile",
        "ruby -S rake assets:precompile",
        "python -m tox",
        "python tools/x.py",
        "node tools/x.js",
        "cargo run --bin x",
        "cargo xtask ci",
        "go run ./cmd/x",
        "go generate ./...",
        "composer install",
        "uv tool run tox",
        "git submodule foreach make",
        "git rebase --exec make main",
        "sed -n 1p notes.txt",
        "tar xf x.tar --to-command=make",
        "/usr/local/bin/test -f notes.txt",
    ] {
        left_alone("", &run(command));
    }
}

#[test]
fn a_command_that_reads_the_whole_checkout_keeps_every_lockfile() {
    for command in [
        "tar czf /tmp/src.tgz .",
        "grep -rn TODO . || true",
        "grep -rn TODO || true",
        "cp -r . /tmp/ctx",
        "zip -r /tmp/out.zip .",
        "git archive HEAD",
        "cat *.lock",
        "cp -r \"$GITHUB_WORKSPACE\" /tmp/ctx",
    ] {
        left_alone("", &run(command));
    }
}

#[test]
fn an_action_or_group_cigen_does_not_know_keeps_every_lockfile() {
    left_alone(
        "",
        "  - uses: pnpm/action-setup@v4\n    with:\n      run_install: true\n",
    );
    left_alone("", "  - uses: some/action@v1\n");
    left_alone(
        "",
        "  - parallel:\n      - run: yarn install\n      - run: make x\n",
    );
}

/// A toolchain's build, lint or test command runs the project's own code (a `build.rs`, specs, a
/// build backend), which may start another toolchain's tools: the default leaves its job alone,
/// and a job's own statement narrows it.
#[test]
fn a_build_or_test_command_narrows_only_by_the_jobs_own_statement() {
    for (command, family, dropped) in [
        ("cargo test --workspace", "rust", "yarn.lock"),
        ("cargo build --release", "rust", "yarn.lock"),
        ("cargo nextest run", "rust", "yarn.lock"),
        ("go test ./...", "go", "Cargo.lock"),
        ("bundle exec rspec", "ruby", "yarn.lock"),
        ("pytest -q", "python", "Gemfile.lock"),
        ("pip install .", "python", "Cargo.lock"),
        ("uv sync", "python", "Cargo.lock"),
        ("tsc --noEmit", "node", "Gemfile.lock"),
        ("vitest run", "node", "Gemfile.lock"),
        ("eslint .", "node", "Gemfile.lock"),
        ("yarn check", "node", "Cargo.lock"),
    ] {
        left_alone("", &run(command));
        let stated = format!("toolchains: [{family}]\n");
        assert!(
            !moves(&repo(&stated, &run(command)), dropped),
            "{command} with {stated}"
        );
    }
}

/// The controls: a job whose every command starts nothing else, or is a toolchain's command
/// that runs no project code, narrows under the default.
#[test]
fn a_job_of_known_commands_narrows() {
    for (steps, kept, dropped) in [
        (
            run("yarn install --immutable\nyarn docs"),
            "yarn.lock",
            "Gemfile.lock",
        ),
        (
            run("bundle install\nbundle check"),
            "Gemfile.lock",
            "yarn.lock",
        ),
        (
            run("cargo fmt --check\ncargo fetch"),
            "Cargo.lock",
            "yarn.lock",
        ),
        (run("sudo -E bundle install"), "Gemfile.lock", "Cargo.lock"),
        (
            run("/usr/bin/cargo fmt --check"),
            "Cargo.lock",
            "Gemfile.lock",
        ),
        (run("go mod download"), "go.sum", "Cargo.lock"),
        (
            "  - parallel:\n      - run: yarn install\n      - run: yarn docs\n".to_string(),
            "yarn.lock",
            "Gemfile.lock",
        ),
    ] {
        assert!(moves(&repo("", &steps), kept), "{kept} after:\n{steps}");
        assert!(
            !moves(&repo("", &steps), dropped),
            "{dropped} after:\n{steps}"
        );
        assert!(
            moves(&repo("", &steps), "mise.toml"),
            "mise.toml after:\n{steps}"
        );
    }
}

/// `package.json` files and the package manager's pin are node's: they follow it.
#[test]
fn package_json_follows_the_node_toolchain() {
    let ruby = "toolchains: [ruby]\n";
    assert!(!moves(
        &repo(ruby, &run("bundle exec rubocop")),
        "package.json"
    ));
    assert!(!moves(
        &repo(ruby, &run("bundle exec rubocop")),
        "web/package.json"
    ));
    let both = "toolchains: [ruby, node]\n";
    assert!(moves(
        &repo(both, &run("bundle exec rubocop")),
        "package.json"
    ));
    assert!(moves(&repo("", &run("yarn lint")), "package.json"));
    assert!(moves(
        &repo("narrow_inputs: false\n", &run("bundle exec rubocop")),
        "package.json"
    ));
}

/// Under a job's own statement the word scan follows a script's `pre` and `post` hooks.
#[test]
fn a_stated_job_reads_a_scripts_hooks() {
    let node = "toolchains: [node]\n";
    assert!(moves(&repo(node, &run("npm run build")), "Gemfile.lock"));
    assert!(moves(&repo(node, &run("yarn site")), "Cargo.lock"));
    assert!(!moves(&repo(node, &run("yarn lint")), "Gemfile.lock"));
}
