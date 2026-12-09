//! Review of #518 (`vouch`): each test failed on 86c0e228 with a false skip or a vouch that
//! counted where it shouldn't. A vouched step lets its own refusal through, never a later step's
//! files: the job runs, or its hash moves when they change.

mod support;

use support::fixture_repo::FixtureRepo;

/// A step the grammar refuses: links written at names cigen can't see.
const LINKS: &str = "for dir in /opt/app/plugins/*/gems; do ln -s \"$dir\" \"plugins/$(basename \"$(dirname \"$dir\")\")/gems\"; done";

/// A config whose job `test` runs `steps` (YAML lines at step indentation), with `commands`
/// (a top-level `commands:` block, or nothing) beside it.
fn config(commands: &str, steps: &str) -> String {
    format!(
        "provider: github\n{commands}workflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
         inputs: ['src/**']\n        steps:\n{steps}"
    )
}

/// A `run:` step of the job holding `lines`, vouched for.
fn vouched(lines: &[&str]) -> String {
    let script: String = lines
        .iter()
        .map(|line| format!("              {line}\n"))
        .collect();
    format!("          - run: |\n{script}            vouch: links gems\n")
}

fn repo(config: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config)
        .write("src/lib.rs", "pub fn one() {}\n")
        .write("tools/hooks/pre-commit", "#!/bin/sh\nexit 0\n")
        .write("bin/make", "#!/bin/sh\nexit 0\n");
    repo.commit("initial");
    repo
}

fn run(repo: &FixtureRepo, args: &[&str]) -> std::process::Output {
    support::cigen()
        .current_dir(repo.path())
        .args(args)
        .output()
        .unwrap()
}

fn hash(repo: &FixtureRepo) -> String {
    let output = run(repo, &["hash", "--job", "test"]);
    assert!(output.status.success(), "{output:?}");
    String::from_utf8_lossy(&output.stderr).to_string() + &String::from_utf8_lossy(&output.stdout)
}

/// `validate --format json` for `config`.
fn validate(config: &str) -> serde_json::Value {
    let output = run(&repo(config), &["validate", "--format", "json"]);
    serde_json::from_slice(&output.stdout).unwrap()
}

/// Why the job always runs, by `validate`'s warning; panics if it may skip.
fn always_runs(config: &str) -> String {
    let report = validate(config);
    assert_eq!(report["valid"], true, "{report}");
    let warnings = report["warnings"].as_array().unwrap();
    let never = warnings
        .iter()
        .find(|warning| warning["code"] == "job_never_skips");
    let message = never.unwrap_or_else(|| panic!("false skip: the job may skip: {report}"));
    message["message"].as_str().unwrap().to_string()
}

/// Edits `file` and asserts the job either always runs or its hash moved.
fn runs_after_edit(config: &str, file: &str) {
    let repo = repo(config);
    let before = hash(&repo);
    if before.contains("used once") {
        return;
    }
    repo.write(file, "#!/bin/sh\nexit 1\n");
    repo.commit("edit");
    assert_ne!(
        before,
        hash(&repo),
        "false skip: editing {file} left the hash"
    );
}

/// The commands `z_setup` (vouched, `setup` its last line) and `a_build` (`build`): read in
/// name order, `a_build` first, though the job runs `z_setup` first.
fn commands(setup: &str, build: &str) -> String {
    format!(
        "commands:\n  z_setup:\n    steps:\n      - run: |\n          {LINKS}\n          {setup}\n        vouch: links gems\n  \
         a_build:\n    steps:\n      - run: {build}\n"
    )
}

/// Why a step after a vouched one that sets later steps' environment is refused.
const ENV: &str = "a step after a vouched step cigen couldn't read that names";

const CALLS: &str = "          - z_setup\n          - a_build\n";

#[test]
fn a_vouched_command_step_reaches_the_steps_of_a_command_read_before_it() {
    let env = config(
        &commands("echo \"$PWD/bin\" >> \"$GITHUB_PATH\"", "make"),
        CALLS,
    );
    runs_after_edit(&env, "bin/make");
    assert!(always_runs(&env).contains(ENV), "{env}");
    // A path outside the project the unread vouched step may have written.
    let outside = config(&commands("echo linked", "sh /opt/bin/tool"), CALLS);
    let why = always_runs(&outside);
    assert!(
        why.contains("a path outside the project after a vouched step"),
        "{why}"
    );
}

#[test]
fn a_vouched_step_that_writes_settings_stays_refused() {
    for setting in [
        "git config core.hooksPath tools/hooks",
        "git config --global core.hooksPath \"$PWD/tools/hooks\"",
        "git -c color.ui=never config alias.ci '!sh tools/ci.sh'",
        "cp tools/hooks/pre-commit .git/hooks/",
        "export GIT_CONFIG_GLOBAL=\"$PWD/tools/gitconfig\"",
        "cat tools/gitconfig >> ~/.gitconfig",
        "npm config set script-shell tools/sh",
        "pnpm config set script-shell tools/sh",
        "yarn config set script-shell tools/sh",
        "echo script-shell=tools/sh >> ~/.npmrc",
        "echo 'yarnPath: tools/yarn.js' > .yarnrc.yml",
        "bundle config set --local path vendor",
        "echo 'BUNDLE_PATH: vendor' > .bundle/config",
        "cp tools/cargo.toml ~/.cargo/config.toml",
        "pip config set global.index-url https://example.com/simple",
        "cp tools/pip.conf ~/.pip/pip.conf",
        "cp tools/docker.json ~/.docker/config.json",
        "echo 'Host *' >> ~/.ssh/config",
        "echo 'machine example.com' >> ~/.netrc",
    ] {
        let steps =
            vouched(&[LINKS, setting]) + "          - run: git commit --allow-empty -m probe\n";
        let config = config("", &steps);
        runs_after_edit(&config, "tools/hooks/pre-commit");
        let why = always_runs(&config);
        assert!(
            why.contains("write settings a later step reads"),
            "{setting}: {why}"
        );
    }
}

#[test]
fn a_workflow_command_in_a_vouched_step_refuses_the_steps_after_it() {
    for command in [
        "echo \"::add-path::$PWD/bin\"",
        "echo \"::set-env name=MODE::ci\"",
        "echo \"::Set-Env name=MODE::ci\"",
    ] {
        let steps = vouched(&[LINKS, command]) + "          - run: make\n";
        let why = always_runs(&config("", &steps));
        assert!(why.contains(ENV), "{command}: {why}");
    }
}

/// `validate`'s errors for `config`, which must not load.
fn errors(config: &str) -> String {
    let report = validate(config);
    assert_eq!(report["valid"], false, "{report}");
    report["errors"].to_string()
}

#[test]
fn a_vouch_inside_a_step_is_an_error_and_never_reaches_the_workflow() {
    let with = format!(
        "          - uses: some-org/run-action@0123456789abcdef0123456789abcdef01234567\n            with:\n              \
         run: |\n                {LINKS}\n              vouch: fine\n"
    );
    let text = config("", &with);
    let errors_with = errors(&text);
    assert!(
        errors_with.contains("step 0 of job `test`"),
        "{errors_with}"
    );
    assert!(errors_with.contains("inside `with`"), "{errors_with}");
    let repo = repo(&text);
    assert!(!run(&repo, &["generate"]).status.success());
    let workflows = repo.path().join(".github/workflows");
    for entry in std::fs::read_dir(&workflows).into_iter().flatten() {
        let text = std::fs::read_to_string(entry.unwrap().path()).unwrap();
        assert!(!text.contains("vouch"), "{text}");
    }
    let env = "          - run: make\n            env:\n              vouch: fine\n";
    assert!(errors(&config("", env)).contains("inside `env`"));
    let call = "          - setup:\n              opts:\n                vouch: fine\n";
    let commands = "commands:\n  setup:\n    parameters:\n      opts:\n        type: string\n        default: x\n    \
                    steps:\n      - run: echo hi\n";
    assert!(errors(&config(commands, call)).contains("inside `setup`"));
}

#[test]
fn a_misspelt_vouch_is_an_error_that_suggests_vouch() {
    for key in ["vouches", "vouched", "vuoch"] {
        let steps = format!("          - run: make\n            {key}: links gems\n");
        let errors = errors(&config("", &steps));
        assert!(errors.contains(&format!("`{key}`")), "{key}: {errors}");
        assert!(errors.contains("did you mean `vouch`?"), "{key}: {errors}");
    }
}

#[test]
fn generate_names_the_jobs_that_skip_on_a_vouch() {
    let repo = repo(&config("", &vouched(&[LINKS])));
    let output = run(&repo, &["generate"]);
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("Note: `test` skip only on a vouch"),
        "{stdout}"
    );
}
