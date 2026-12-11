//! `trust_inputs` on any kind of step cigen refuses (a `uses:` step, a step in a command), on a
//! job key (a variable the job's `env:` sets), and with no chain: the steps after a trusted one
//! are read as if it were read and found clean, a `uses:` step and a module's end-of-job shell
//! step included, which `vouch:` used to refuse.

mod support;

use support::fixture_repo::FixtureRepo;

/// A line the grammar refuses: links written at names cigen can't see.
const LINKS: &str = "for dir in /opt/app/plugins/*/gems; do name=$(basename \"$(dirname \"$dir\")\"); \
                     ln -s \"$dir\" \"plugins/$name/gems\"; done";

const LINT: &str = "golangci/golangci-lint-action@0123456789abcdef0123456789abcdef01234567";

fn trusted(script: &str) -> String {
    format!("          - run: {script:?}\n            trust_inputs: links gems from the image\n")
}

fn step(script: &str) -> String {
    format!("          - run: {script:?}\n")
}

fn uses(action: &str, extra: &str) -> String {
    format!("          - uses: {action}\n{extra}")
}

/// The config of a GitHub job `test` with `job` lines in it and `steps`, and `top` before
/// `workflows:`.
fn config(top: &str, job: &str, steps: &[String]) -> String {
    format!(
        "provider: github\n{top}workflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n{job}        \
         inputs: ['src/**']\n        steps:\n{}",
        steps.concat()
    )
}

fn repo(config: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config)
        .write("src/lib.rs", "pub fn one() {}\n")
        .write("tools/run_me.sh", "echo one\n")
        .write(
            ".github/actions/js/action.yml",
            "name: js\nruns:\n  using: node20\n  main: index.js\n",
        )
        .write(".github/actions/js/index.js", "console.log(1)\n")
        .write(
            ".github/actions/x/action.yml",
            "name: x\nruns:\n  using: composite\n  steps:\n    - run: go vet ./...\n      shell: bash\n",
        );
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

fn validate(repo: &FixtureRepo) -> serde_json::Value {
    serde_json::from_slice(&run(repo, &["validate", "--format", "json"]).stdout).unwrap()
}

/// Whether `config` loads with no job that never skips; panics with the report otherwise when
/// `expect` says it should.
fn skips(config: &str) -> bool {
    let report = validate(&repo(config));
    report["valid"] == true && !report["warnings"].to_string().contains("job_never_skips")
}

/// The errors `validate` gives for `config`, as text.
fn errors(config: &str) -> String {
    let report = validate(&repo(config));
    assert_eq!(report["valid"], false, "{report}");
    report["errors"].to_string()
}

#[test]
fn the_steps_after_a_trusted_one_need_nothing() {
    for later in [
        // Each ran after a vouched step and was refused for it.
        step("sh tools/run_me.sh"),
        step("make -f /tmp/rules.mk"),
        uses(LINT, ""),
        uses("./.github/actions/x", ""),
    ] {
        let text = config("", "", &[trusted(LINKS), later.clone()]);
        assert!(skips(&text), "{later}: {}", validate(&repo(&text)));
    }
    // A trusted step that names `$GITHUB_ENV` leaves nothing for later steps either.
    let env = "bus=$(dbus-daemon --session --print-address); echo \"BUS=$bus\" >> \"$GITHUB_ENV\"";
    let text = config("", "", &[trusted(env), step("sh tools/run_me.sh")]);
    assert!(skips(&text), "{}", validate(&repo(&text)));
    // Nor does one that may install git hooks: a later git command is read as usual.
    let pnpm = uses(
        "pnpm/action-setup@0123456789abcdef0123456789abcdef01234567",
        "            with:\n              run_install: true\n            trust_inputs: its install runs no hook\n",
    );
    let text = config("", "", &[pnpm, step("git diff --exit-code")]);
    assert!(skips(&text), "{}", validate(&repo(&text)));
    // A later step cigen refuses on its own still is.
    let text = config("", "", &[trusted(LINKS), step("eval \"$CMD\"")]);
    assert!(errors(&text).contains("step 1 (`eval"), "{}", errors(&text));
}

#[test]
fn a_module_shell_step_at_the_end_follows_a_trusted_step() {
    let text = format!(
        "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: cimg/rust:1.85.0\n        \
         modules: [rust, kache]\n        inputs: ['src/**']\n        steps:\n{}",
        trusted(LINKS)
    );
    let repo = repo(&text);
    repo.write("Cargo.toml", "[package]\nname = \"fixture\"\n")
        .write("Cargo.lock", "version = 4\n")
        .write("rust-toolchain.toml", "[toolchain]\nchannel = \"1.85.0\"\n");
    repo.commit("rust");
    let report = validate(&repo);
    assert_eq!(report["valid"], true, "{report}");
    assert!(
        !report["warnings"].to_string().contains("job_never_skips"),
        "{report}"
    );
    let generate = run(&repo, &["generate"]);
    assert!(generate.status.success(), "{generate:?}");
    let stderr = String::from_utf8_lossy(&generate.stderr);
    assert!(!stderr.contains("always runs"), "{stderr}");
}

#[test]
fn trust_inputs_covers_a_uses_step_cigen_refuses() {
    // Only a composite or Docker action hashes: a JavaScript one is refused.
    let refused = config("", "", &[uses("./.github/actions/js", "")]);
    let text = errors(&refused);
    assert!(
        text.contains("step 0 (`uses: ./.github/actions/js`)"),
        "{text}"
    );
    assert!(
        text.contains(r#"["workflows","ci","jobs","test","steps","0"]"#),
        "{text}"
    );
    let trusted = config(
        "",
        "",
        &[uses(
            "./.github/actions/js",
            "            trust_inputs: prints a version only\n",
        )],
    );
    let repo = repo(&trusted);
    let report = validate(&repo);
    assert_eq!(report["valid"], true, "{report}");
    let hash = |repo: &FixtureRepo| run(repo, &["hash", "--job", "test"]);
    let output = hash(&repo);
    assert!(output.status.success(), "{output:?}");
    assert!(
        !String::from_utf8_lossy(&output.stderr).contains("used once"),
        "{output:?}"
    );
    // The action's own files are still hashed.
    let before = output.stdout;
    repo.write(".github/actions/js/index.js", "console.log(2)\n");
    repo.commit("edit");
    assert_ne!(before, hash(&repo).stdout);
}

#[test]
fn trust_inputs_covers_a_step_in_a_command() {
    let commands = format!(
        "commands:\n  link_gems:\n    steps:\n      - name: Link gems\n        run: {LINKS:?}\n{{trust}}"
    );
    let job = |trust: &str| {
        config(
            &commands.replace("{trust}", trust),
            "",
            &[
                "          - link_gems\n".to_string(),
                step("sh tools/run_me.sh"),
            ],
        )
    };
    let text = errors(&job(""));
    assert!(
        text.contains(r#"["commands","link_gems","steps","0"]"#),
        "{text}"
    );
    assert!(
        text.contains("step 0 `Link gems` of command `link_gems` (in job `test`)"),
        "{text}"
    );
    assert!(skips(&job(
        "        trust_inputs: links gems from the image\n"
    )));
}

#[test]
fn a_job_key_cigen_refuses_takes_the_jobs_trust_inputs() {
    let env = "        env:\n          HOME: /home/runner/work\n";
    let refused = config("", env, &[step("sh tools/run_me.sh")]);
    let text = errors(&refused);
    assert!(text.contains("`env.HOME` set in an `env:`"), "{text}");
    assert!(
        text.contains(r#"["workflows","ci","jobs","test","env"]"#),
        "{text}"
    );
    assert!(text.contains("trust_inputs: { env.HOME:"), "{text}");
    let trust = "        trust_inputs:\n          env.HOME: setup writes only files from the inputs there\n";
    assert!(skips(&config(
        "",
        &format!("{env}{trust}"),
        &[step("sh tools/run_me.sh")]
    )));
    // It covers that key only, never a step.
    let both = config("", &format!("{env}{trust}"), &[step(LINKS)]);
    assert!(
        errors(&both).contains("step 0 (`for dir in"),
        "{}",
        errors(&both)
    );
    // A key it doesn't refuse, or one it doesn't set, is a warning; another kind of key an error.
    let unneeded = config("", trust, &[step("sh tools/run_me.sh")]);
    let report = validate(&repo(&unneeded));
    assert!(
        report["warnings"]
            .to_string()
            .contains("trust_inputs_unneeded"),
        "{report}"
    );
    let wrong = config(
        "",
        "        trust_inputs:\n          steps: no\n",
        &[step("make")],
    );
    assert!(
        errors(&wrong).contains("isn't a key it can trust"),
        "{}",
        errors(&wrong)
    );
}

#[test]
fn trust_inputs_goes_only_on_a_run_or_uses_step_with_a_reason() {
    let commands = "commands:\n  setup:\n    steps:\n      - run: echo hi\n";
    let call = "          - setup: {}\n            trust_inputs: fine\n";
    assert!(errors(&config(commands, "", &[call.to_string()])).contains("calls `setup`"));
    let modules = "          - modules: all\n            trust_inputs: fine\n";
    assert!(errors(&config("", "", &[modules.to_string()])).contains("`- modules:` step"));
    for reason in ["\"\"", "\"  \"", "", "3"] {
        let empty = format!("          - run: make\n            trust_inputs: {reason}\n");
        let text = errors(&config("", "", &[empty]));
        assert!(text.contains("isn't a reason in text"), "{reason}: {text}");
    }
    let inside =
        "          - run:\n              command: make\n              trust_inputs: fine\n";
    assert!(errors(&config("", "", &[inside.to_string()])).contains("inside `run:`"));
    let misspelt = "          - run: make\n            trust_input: fine\n";
    assert!(
        errors(&config("", "", &[misspelt.to_string()])).contains("did you mean `trust_inputs`")
    );
    // A stand-in's steps are never read, so a trust there is an error, as is a misspelt one.
    for (key, says) in [
        ("trust_inputs", "`when_skipped:` has `trust_inputs`"),
        ("trust_input", "did you mean `trust_inputs`"),
    ] {
        let stand_in = format!(
            "        when_skipped:\n          steps:\n            - run: echo skipped\n              {key}: fine\n"
        );
        let text = errors(&config("", &stand_in, &[step("make")]));
        assert!(text.contains(says), "{key}: {text}");
        assert!(
            text.contains(r#""when_skipped","steps","0"]"#),
            "{key}: {text}"
        );
    }
}
