//! #518 round 3's MUST: a `uses:` or `- modules:` step after a vouched step cigen couldn't read
//! may run a program the vouched step replaced, and can't hold a vouch, so the job always runs
//! until it moves before the vouched step. K1b: the vouched step links `tools/bin/go` over
//! `/usr/local/bin/go`, then `golangci-lint-action` runs `go` from `PATH`. Each case below
//! false-skipped on 05beae88.

mod support;

use support::fixture_repo::FixtureRepo;

/// A line the grammar refuses: links written at names cigen can't see.
const LINKS: &str = "for dir in /opt/app/plugins/*/gems; do ln -s \"$dir\" \"plugins/$(basename \"$(dirname \"$dir\")\")/gems\"; done";

/// K1b's vouched step: the gem links, then `go` from the project put on `PATH`.
fn vouched() -> String {
    format!(
        "          - run: |\n              {LINKS}\n              ln -sf \"$PWD/$TOOLS/go\" /usr/local/bin/go\n            \
         vouch: links gems and the pinned go\n"
    )
}

const LINT: &str = "golangci/golangci-lint-action@0123456789abcdef0123456789abcdef01234567";

const DOCKER: &str =
    "docker://alpine@sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn uses(action: &str) -> String {
    format!("          - uses: {action}\n")
}

/// The config of a job `test` with `TOOLS` set, `modules` and `steps`.
fn config(modules: &str, steps: &[String]) -> String {
    format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
         env:\n          TOOLS: tools/bin\n{modules}        inputs: ['src/**']\n        steps:\n{}",
        steps.concat()
    )
}

fn repo(config: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config)
        .write("src/lib.rs", "pub fn one() {}\n")
        .write("tools/bin/go", "#!/bin/sh\nexit 0\n")
        .write(
            ".github/actions/x/action.yml",
            "name: x\nruns:\n  using: composite\n  steps:\n    - run: go vet ./...\n      shell: bash\n",
        )
        .write("Gemfile", "source 'https://rubygems.org'\ngem 'rake'\n")
        .write("Gemfile.lock", "GEM\n  specs:\n    rake (13.2.1)\n")
        .write(".ruby-version", "3.4\n");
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
    String::from_utf8_lossy(&output.stdout).to_string()
}

/// Why the job always runs, by `validate`'s warning, or None when it may skip.
fn never_skips(config: &str) -> Option<String> {
    let output = run(&repo(config), &["validate", "--format", "json"]);
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["valid"], true, "{report}");
    let warnings = report["warnings"].as_array().unwrap();
    (warnings.iter())
        .find(|warning| warning["code"] == "job_never_skips")
        .map(|warning| warning["message"].as_str().unwrap().to_string())
}

/// What a `uses:` or `- modules:` step after an unread vouched step says.
const REPLACED: &str = "which may have replaced programs it runs";

/// Asserts `steps` (with `modules`) always run for `later`, and skip with it moved first.
fn refused_after_and_skips_before(modules: &str, later: &str, label: &str) {
    let after = config(modules, &[vouched(), later.to_string()]);
    let why = never_skips(&after).unwrap_or_else(|| panic!("false skip: {after}"));
    assert!(why.contains(REPLACED), "{why}");
    assert!(
        why.contains(&format!("step {label} runs after vouched step")),
        "{why}"
    );
    assert!(why.contains("move it before the vouched step"), "{why}");
    let before = config(modules, &[later.to_string(), vouched()]);
    assert_eq!(never_skips(&before), None, "{before}");
    let repo = repo(&before);
    let base = hash(&repo);
    repo.write("src/lib.rs", "pub fn two() {}\n");
    repo.commit("edit");
    assert_ne!(base, hash(&repo), "false skip: {before}");
}

#[test]
fn an_action_after_a_vouched_step_makes_the_job_run() {
    // K1b, and the other kinds of `uses:`.
    for (action, label) in [
        (LINT, format!("`uses: {LINT}`")),
        (
            "./.github/actions/x",
            "`uses: ./.github/actions/x`".to_string(),
        ),
        (DOCKER, format!("`uses: {DOCKER}`")),
    ] {
        refused_after_and_skips_before("", &uses(action), &label);
    }
}

#[test]
fn a_local_composite_action_after_a_vouched_step_is_read_as_after_it() {
    // N1/N3: the hash's walk reads the composite action's `run:` steps as after the vouched step
    // (`Carried::unnamed`), besides refusing the `uses:` step itself.
    let repo = repo(&config("", &[vouched(), uses("./.github/actions/x")]));
    let output = run(&repo, &["hash", "--job", "test"]);
    assert!(output.status.success(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    for warning in [
        "a local action (`./.github/actions/x`) whose steps may run a file an earlier step wrote; \
         this hash is used once and the job runs",
        "step `uses: ./.github/actions/x` runs after vouched step",
    ] {
        assert!(stderr.contains(warning), "{stderr}");
    }
}

#[test]
fn modules_placed_after_a_vouched_step_make_the_job_run() {
    let ruby = "        modules: [ruby]\n";
    let marker = "          - modules: all\n";
    refused_after_and_skips_before(ruby, marker, "`- modules: all`");
    let repo = repo(&config(ruby, &[vouched(), marker.to_string()]));
    // Generating reads the job with its modules expanded, the marker replaced by their steps.
    let generate = run(&repo, &["generate"]);
    assert!(generate.status.success(), "{generate:?}");
    let stderr = String::from_utf8_lossy(&generate.stderr);
    let expanded =
        "job `test` always runs: its steps hold step `- modules:` (the steps it places) runs after";
    assert!(stderr.contains(expanded), "{stderr}");
    // The steps a module adds unplaced run before the job's own, so before any vouched step.
    let unplaced = config(
        ruby,
        &[vouched(), "          - run: echo done\n".to_string()],
    );
    assert_eq!(never_skips(&unplaced), None, "{unplaced}");
}

#[test]
fn explain_validate_and_generate_say_a_later_action_can_only_move() {
    let repo = repo(&config("", &[vouched(), uses(LINT)]));
    let named = format!("step `uses: {LINT}` runs after vouched step `for dir in");
    let explain = String::from_utf8(run(&repo, &["explain", "test"]).stdout).unwrap();
    assert!(
        explain.contains(&format!("makes a later step always run: {named}")),
        "{explain}"
    );
    assert!(!explain.contains("vouch it too"), "{explain}");
    let generate = run(&repo, &["generate"]);
    let stdout = String::from_utf8_lossy(&generate.stdout);
    assert!(
        stdout.contains(&format!("Note: in job `test`, {named}")),
        "{stdout}"
    );
    let validate = run(&repo, &["validate"]);
    let text = String::from_utf8_lossy(&validate.stdout).to_string()
        + &String::from_utf8_lossy(&validate.stderr);
    assert!(text.contains("can only move"), "{text}");
}

#[test]
fn an_action_after_a_commands_unread_vouched_step_makes_the_job_run() {
    // Commands are read after the job's own steps, so the action is refused when they're read
    // again after the command's vouched step (`Walk::job`).
    let commands = format!(
        "commands:\n  setup:\n    steps:\n      - run: |\n          {LINKS}\n        vouch: links gems\n"
    );
    let steps = ["          - setup\n".to_string(), uses(LINT)];
    let text = config("", &steps).replacen("workflows:", &format!("{commands}workflows:"), 1);
    let why = never_skips(&text).unwrap_or_else(|| panic!("false skip: {text}"));
    assert!(why.contains(REPLACED), "{why}");
}

/// A CircleCI job `test` with the rust and kache modules and `steps`.
fn kache_config(steps: &[String]) -> String {
    format!(
        "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: cimg/rust:1.85.0\n        \
         env:\n          TOOLS: tools/bin\n        modules: [rust, kache]\n        inputs: ['src/**']\n        \
         steps:\n{}",
        steps.concat()
    )
}

#[test]
fn a_shell_step_a_module_adds_at_the_end_follows_every_vouched_step() {
    // Coordinator's ruling on round 4: kache's `Stop kache` runs `rm` and `mkdir` by name in the
    // job's shell at its end, where `PATH` may lead into the project after an unread vouched
    // step, and it can't move. `save_cache` runs nothing in the shell, so it isn't named.
    let text = kache_config(&[vouched()]);
    let repo = repo(&text);
    repo.write("Cargo.toml", "[package]\nname = \"fixture\"\n")
        .write("Cargo.lock", "version = 4\n")
        .write("rust-toolchain.toml", "[toolchain]\nchannel = \"1.85.0\"\n");
    repo.commit("rust");
    let named =
        "step `Stop kache`, which a module adds at the end of the job, runs after vouched step";
    let validate = run(&repo, &["validate", "--format", "json"]);
    let report: serde_json::Value = serde_json::from_slice(&validate.stdout).unwrap();
    let warnings = report["warnings"].to_string();
    assert!(warnings.contains("job_never_skips"), "{report}");
    assert!(warnings.contains(named), "{report}");
    assert!(
        warnings.contains("rewrite the vouched step so cigen reads all of it"),
        "{report}"
    );
    assert!(!warnings.contains("`Save the kache store`"), "{report}");
    let generate = run(&repo, &["generate"]);
    assert!(generate.status.success(), "{generate:?}");
    let stdout = String::from_utf8_lossy(&generate.stdout);
    assert!(
        stdout.contains(&format!("Note: in job `test`, {named}")),
        "{stdout}"
    );
    let stderr = String::from_utf8_lossy(&generate.stderr);
    assert!(
        stderr.contains("job `test` always runs: its steps hold step `Stop kache`"),
        "{stderr}"
    );
    // Without the vouched step the job can skip.
    let plain = text.replace(&vouched(), "          - run: echo done\n");
    repo.write(".cigen/config.yml", &plain);
    repo.commit("no vouch");
    let validate = run(&repo, &["validate", "--format", "json"]);
    let report: serde_json::Value = serde_json::from_slice(&validate.stdout).unwrap();
    assert!(
        !report["warnings"].to_string().contains("job_never_skips"),
        "{report}"
    );
}
