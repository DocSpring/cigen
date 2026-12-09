//! #518 round 3: a vouch covers its own step, not what it leaves behind. A vouched step cigen
//! couldn't read may have written project files or put one on `PATH`, so every later step that
//! may run anything is refused unless it's vouched for too (round 2's G14b to G21), and the files
//! and directories a vouched step names from where it runs (`$PWD/tools/m.sh`, `cp -r tools …`)
//! are hashed (G20, G22, G23, G21). Each test failed on 3e27c2a9 with a false skip.

mod support;

use support::fixture_repo::FixtureRepo;

/// A line the grammar refuses: links written at names cigen can't see.
const LINKS: &str = "for dir in /opt/app/plugins/*/gems; do ln -s \"$dir\" \"plugins/$(basename \"$(dirname \"$dir\")\")/gems\"; done";

/// A `run:` step holding `lines`, vouched for with `reason`.
fn vouched(lines: &[&str], reason: &str) -> String {
    let script: String = lines
        .iter()
        .map(|line| format!("              {line}\n"))
        .collect();
    format!("          - run: |\n{script}            vouch: {reason}\n")
}

/// A plain `run:` step.
fn step(script: &str) -> String {
    format!("          - run: {script}\n")
}

/// The config of a job `test` running `steps`.
fn config(steps: &[String]) -> String {
    format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
         inputs: ['src/**']\n        steps:\n{}",
        steps.concat()
    )
}

fn repo(config: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config)
        .write("src/lib.rs", "pub fn one() {}\n")
        .write("tools/x.sh", "#!/bin/sh\nexit 0\n")
        .write("tools/m.sh", "#!/bin/sh\nexit 0\n")
        .write("tools/x.so", "so\n")
        .write("tools/x.py", "print(1)\n");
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

/// Asserts editing `file` moves the job's hash.
fn hash_moves(config: &str, file: &str) {
    let repo = repo(config);
    let before = hash(&repo);
    repo.write(file, "#!/bin/sh\nexit 1\n");
    repo.commit("edit");
    assert_ne!(before, hash(&repo), "false skip: editing {file}: {config}");
}

/// What a later step refused after a vouched one says.
const AFTER: &str =
    "after a vouched step cigen couldn't read, which may have written project files";

#[test]
fn a_step_after_a_vouched_download_runs_unless_vouched_too() {
    let download = "curl -sSf https://example.com/x > tools/x.sh";
    let first = vouched(&[LINKS, download], "downloads the tool");
    let why = never_skips(&config(&[first.clone(), step("sh tools/x.sh")]));
    let why = why.expect("false skip: the later step runs what the vouched one wrote");
    assert!(why.contains(AFTER), "{why}");
    // Vouching both lets the job skip, with every input still moving the hash.
    let both = |reason: &str, text: &str| config(&[first.clone(), vouched(&[text], reason)]);
    let skips = both("runs the downloaded tool", "sh tools/x.sh");
    assert_eq!(never_skips(&skips), None);
    hash_moves(&skips, "tools/x.sh");
    let base = hash(&repo(&skips));
    assert_ne!(base, hash(&repo(&both("runs the tool", "sh tools/x.sh"))));
    assert_ne!(
        base,
        hash(&repo(&both("runs the downloaded tool", "sh tools/x.sh -v")))
    );
    let other = config(&[
        vouched(&[LINKS, download], "fetches"),
        vouched(&["sh tools/x.sh"], "runs the downloaded tool"),
    ]);
    assert_ne!(base, hash(&repo(&other)));
}

#[test]
fn a_vouched_last_step_leaves_the_steps_before_it_as_they_were() {
    let steps = [step("sh tools/x.sh"), vouched(&[LINKS], "links gems")];
    assert_eq!(never_skips(&config(&steps)), None);
    hash_moves(&config(&steps), "tools/x.sh");
    // Steps that run nothing may follow it.
    let steps = [vouched(&[LINKS], "links gems"), step("echo done")];
    assert_eq!(never_skips(&config(&steps)), None);
}

#[test]
fn a_vouched_step_that_sets_up_a_later_command_makes_the_job_run() {
    for (name, tail, later) in [
        (
            "G14b",
            "echo \"$PWD/tools/x.so\" > /etc/ld.so.preload",
            "make",
        ),
        (
            "G17",
            "echo \"import runpy; runpy.run_path(\\\"$PWD/tools/x.py\\\")\" > \"$(python3 -c \"import site;print(site.getsitepackages()[0])\")/x.pth\"",
            "python3 -m pytest",
        ),
        (
            "G18",
            "printf \"#!/bin/sh\\nexec sh $PWD/tools/m.sh\\n\" > /usr/local/bin/make",
            "make",
        ),
        (
            "G19",
            "ln -sf \"$PWD/tools/m.sh\" /usr/local/bin/make",
            "make",
        ),
        (
            "G19d",
            "mkdir -p ~/.local/bin && ln -sf \"$PWD/tools/m.sh\" ~/.local/bin/make",
            "make",
        ),
        (
            "G21",
            "cp -r tools /usr/local/tools && ln -sf /usr/local/tools/m.sh /usr/local/bin/make",
            "make",
        ),
    ] {
        let config = config(&[vouched(&[LINKS, tail], "links gems"), step(later)]);
        let why = never_skips(&config).unwrap_or_else(|| panic!("{name}: false skip: {config}"));
        assert!(why.contains(AFTER), "{name}: {why}");
    }
}

#[test]
fn a_vouched_step_names_files_from_where_it_runs() {
    for (name, tail) in [
        ("G20", "sh \"$PWD/tools/m.sh\""),
        ("G22", "sh \"${PWD}/tools/m.sh\""),
        ("G23", "sh \"$(pwd)/tools/m.sh\""),
        ("backticks", "sh \"`pwd`/tools/m.sh\""),
        ("option", "make --file=$PWD/tools/m.sh"),
    ] {
        let config = config(&[vouched(&[LINKS, tail], "runs the tool"), step("echo done")]);
        assert_eq!(never_skips(&config), None, "{name}");
        hash_moves(&config, "tools/m.sh");
    }
}

#[test]
fn a_directory_a_vouched_step_names_is_hashed() {
    for tail in [
        "cp -r tools /opt/tools",
        "cp -r tools/ /opt/tools",
        "cp -r \"$PWD/tools\" /opt/tools",
    ] {
        let config = config(&[vouched(&[LINKS, tail], "copies the tools")]);
        assert_eq!(never_skips(&config), None, "{tail}");
        hash_moves(&config, "tools/m.sh");
    }
}

#[test]
fn explain_validate_and_generate_name_the_later_step_a_vouch_refuses() {
    let config = config(&[vouched(&[LINKS], "links gems"), step("make")]);
    let repo = repo(&config);
    let explain = String::from_utf8(run(&repo, &["explain", "test"]).stdout).unwrap();
    let named = "step `make` runs after vouched step `for dir in";
    assert!(
        explain.contains("makes a later step always run: "),
        "{explain}"
    );
    assert!(explain.contains(named), "{explain}");
    assert!(
        explain.contains("vouch it too, or move it before"),
        "{explain}"
    );
    let generate = run(&repo, &["generate"]);
    let stdout = String::from_utf8_lossy(&generate.stdout);
    assert!(
        stdout.contains(&format!("Note: in job `test`, {named}")),
        "{stdout}"
    );
    let validate = String::from_utf8(run(&repo, &["validate"]).stderr).unwrap()
        + &String::from_utf8(run(&repo, &["validate"]).stdout).unwrap();
    assert!(validate.contains("not what it leaves behind"), "{validate}");
}

/// The commands `z_setup` (vouched, unread) and `a_build` (`build`): read in name order, after
/// the job's own steps, so every step is read again after `z_setup`.
fn commands(build: &str) -> String {
    format!(
        "commands:\n  z_setup:\n    steps:\n      - run: |\n          {LINKS}\n        vouch: links gems\n  \
         a_build:\n    steps:\n      - run: {build}\n"
    )
}

/// `config` with `commands` (a top-level `commands:` block) before its workflows.
fn with_commands(commands: &str, steps: &[String]) -> String {
    config(steps).replacen("workflows:", &format!("{commands}workflows:"), 1)
}

#[test]
fn reading_again_after_a_vouched_command_step_adds_no_note() {
    // R8: the job's own vouched step, read again after the command's, notes only what the first
    // reading refused (the links), not its `make` refused for coming after the command's step.
    let steps = [
        vouched(&["make", LINKS], "own links"),
        "          - z_setup\n".to_string(),
        "          - a_build\n".to_string(),
    ];
    let text = with_commands(&commands("echo built"), &steps);
    let output = run(&repo(&text), &["validate", "--format", "json"]);
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let own = (report["warnings"].as_array().unwrap().iter())
        .filter(|warning| warning["code"] == "vouched_step")
        .map(|warning| warning["message"].as_str().unwrap())
        .find(|message| message.contains("\"own links\""))
        .unwrap_or_else(|| panic!("{report}"));
    assert!(own.contains("the vouch overrides: "), "{own}");
    assert!(own.contains("a path built from a variable"), "{own}");
    assert!(!own.contains("after a vouched step"), "{own}");
    // A later unvouched step that runs something is refused after the command's step.
    let make = with_commands(&commands("make"), &steps);
    let why = never_skips(&make).expect("false skip: `make` after the command's vouched step");
    assert!(why.contains(AFTER), "{why}");
}
