//! The step that checks a job's shared files, run in `sh -e` as GitHub runs a step in a
//! container: each way it can fail says why, and names the file.
use super::check_command;
use std::process::Command;

const FILES: [(&str, &str); 2] = [
    (
        ".github/cigen/steps/sample.sh",
        "#!/bin/sh\necho ran the script\n",
    ),
    (".github/cigen/sample/action.yml", "name: sample\n"),
];

/// Runs the check in a workspace holding `files`, with `path` as the step's `PATH`. Returns
/// whether it passed, and what it printed.
fn run(files: &[(&str, &str)], path: &str) -> (bool, String) {
    let workspace = tempfile::tempdir().unwrap();
    for (name, content) in files {
        let full = workspace.path().join(name);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, content).unwrap();
    }
    let expected: Vec<(String, String)> = FILES
        .iter()
        .map(|(name, content)| (name.to_string(), content.to_string()))
        .collect();
    let output = Command::new("/bin/sh")
        .arg("-ec")
        .arg(check_command(&expected.iter().collect::<Vec<_>>(), true))
        .env_clear()
        .env("PATH", path)
        .env("GITHUB_WORKSPACE", workspace.path())
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    (output.status.success(), text)
}

fn system_path() -> String {
    std::env::var("PATH").unwrap()
}

#[test]
fn the_generated_files_pass() {
    let (passed, text) = run(&FILES, &system_path());
    assert!(passed, "{text}");
}

#[test]
fn an_edited_or_missing_file_fails_the_check_and_is_named() {
    let edited = [FILES[0], (FILES[1].0, "name: edited\n")];
    for files in [&edited[..], &FILES[..1]] {
        let (passed, text) = run(files, &system_path());
        assert!(!passed, "{text}");
        assert!(
            text.contains(&format!("{}: FAILED", FILES[1].0))
                && text.contains(
                    "::error::cigen's files fail their check (above): run cigen generate"
                ),
            "{text}"
        );
    }
}

#[test]
fn a_runner_without_a_sha256_tool_fails_the_check() {
    // An empty PATH: no sha256sum, no shasum. `command`, `read`, `echo` and `[` are the shell's.
    let empty = tempfile::tempdir().unwrap();
    let (passed, text) = run(&FILES, &empty.path().display().to_string());
    assert!(!passed, "{text}");
    assert!(
        text.contains("sha256sum") && text.contains("shasum"),
        "{text}"
    );
    assert!(
        text.contains("::error::cigen's files fail their check"),
        "{text}"
    );
}

#[test]
fn an_action_names_the_files_it_runs() {
    let candidates = vec![
        ("a/x.sh".to_string(), "echo x\n".to_string()),
        (
            "a/act/action.yml".to_string(),
            "run: sh a/x.sh\n".to_string(),
        ),
        ("a/y.sh".to_string(), "echo y\n".to_string()),
    ];
    let named = super::named(&["uses: ./a/act\n"], &candidates);
    let paths: Vec<&str> = named.iter().map(|(path, _)| path.as_str()).collect();
    assert_eq!(paths, ["a/x.sh", "a/act/action.yml"]);
}

/// Runs `insert_check` on one step whose `run:` is `text`, among the skip actions (`skip-start`
/// runs the install script) and the install script, and returns the check's `run:`.
fn check_of(text: &str) -> String {
    let candidates = vec![
        (
            super::START_FILE.to_string(),
            "run: sh .github/cigen/install.sh\n".to_string(),
        ),
        (super::END_FILE.to_string(), "end\n".to_string()),
        (
            crate::install::INSTALL_SCRIPT.to_string(),
            "install\n".to_string(),
        ),
    ];
    let mut step = serde_yaml::Mapping::new();
    step.insert("run".into(), text.into());
    let mut steps = vec![serde_yaml::Value::Mapping(step)];
    assert!(super::insert_check(&mut steps, 0, Some("bash"), &candidates, false, false).unwrap());
    steps[0]["run"].as_str().unwrap().to_string()
}

#[test]
fn skip_end_and_an_install_script_only_skip_start_runs_are_left_to_skip_start() {
    let run = check_of("uses ./.github/cigen/skip-start ./.github/cigen/skip-end");
    assert!(
        run.contains("  .github/cigen/skip-start/action.yml\n"),
        "{run}"
    );
    assert!(!run.contains("skip-end"), "{run}");
    assert!(!run.contains("install.sh"), "{run}");
}

#[test]
fn a_job_that_runs_the_install_script_itself_checks_it() {
    let run = check_of(
        "uses ./.github/cigen/skip-start ./.github/cigen/skip-end .github/cigen/install.sh",
    );
    assert!(
        run.contains("  .github/cigen/skip-start/action.yml\n"),
        "{run}"
    );
    assert!(run.contains("  .github/cigen/install.sh\n"), "{run}");
    assert!(!run.contains("skip-end"), "{run}");
}

/// A runner with `shasum` but no `sha256sum` (macOS) checks with `shasum`, and an edited file
/// still fails there.
#[test]
fn a_runner_with_only_shasum_checks_with_it() {
    let Ok(shasum) = which("shasum") else {
        eprintln!("no shasum on this machine: skipped");
        return;
    };
    let bin = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(shasum, bin.path().join("shasum")).unwrap();
    let path = bin.path().display().to_string();
    let (passed, text) = run(&FILES, &path);
    assert!(passed, "{text}");
    let edited = [FILES[0], (FILES[1].0, "name: edited\n")];
    let (passed, text) = run(&edited, &path);
    assert!(!passed, "{text}");
    assert!(text.contains(&format!("{}: FAILED", FILES[1].0)), "{text}");
}

fn which(tool: &str) -> Result<std::path::PathBuf, ()> {
    std::env::var("PATH")
        .unwrap()
        .split(':')
        .map(|dir| std::path::Path::new(dir).join(tool))
        .find(|path| path.is_file())
        .ok_or(())
}
