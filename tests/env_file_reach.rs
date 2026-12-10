//! #529: an environment-file write (`$GITHUB_PATH`) the step doesn't name, which #525's search
//! of named files missed: a script the named one runs, a task runner's default file (`make` a
//! `Makefile`, `npm run` a `package.json` script), and a local composite action, whichever comes
//! first. Each makes the job unhashable (a new hash on every run of the same commit); without
//! the write it keeps a stable hash.

mod support;

use support::fixture_repo::FixtureRepo;

const WRITES: &str = "echo \"$PWD/bin\" >> \"$GITHUB_PATH\"\n";
const PLAIN: &str = "echo setting up\n";

/// `cigen hash --job test` with `steps` (YAML list items) and `files`.
fn hash(steps: &str, files: &[(&str, &str)]) -> String {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
             inputs: ['src/**']\n        steps:\n{steps}"
        ),
    )
    .write("bin/make", "#!/bin/sh\necho not make\n")
    .write("src/lib.rs", "pub fn one() {}\n");
    for (path, text) in files {
        repo.write(path, text);
    }
    repo.commit("a job");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// Steps running each of `commands`, then `make`.
fn runs(commands: &[&str]) -> String {
    (commands.iter().chain(["make"].iter()))
        .map(|command| format!("          - run: {command}\n"))
        .collect()
}

/// With `write` as the writing file's text the job is unhashable; with [`PLAIN`] it isn't.
fn unhashable_only_when_written(
    steps: &str,
    files: impl Fn(&'static str) -> Vec<(&'static str, String)>,
) {
    let with = |text| {
        let owned = files(text);
        let borrowed: Vec<(&str, &str)> = owned.iter().map(|(p, t)| (*p, t.as_str())).collect();
        hash(steps, &borrowed)
    };
    assert_ne!(with(WRITES), with(WRITES), "{steps}: the write went unseen");
    assert_eq!(
        with(PLAIN),
        with(PLAIN),
        "{steps}: no write, yet unhashable"
    );
}

#[test]
fn a_script_the_named_script_runs() {
    unhashable_only_when_written(&runs(&["sh tools/a.sh"]), |text| {
        vec![
            ("tools/a.sh", "sh tools/b.sh\n".into()),
            ("tools/b.sh", text.into()),
        ]
    });
}

#[test]
fn a_task_runners_default_file() {
    for (command, file, recipe) in [
        ("make setup", "Makefile", "setup:\n\t"),
        ("rake setup", "Rakefile", "task :setup do\n  sh '"),
        ("just setup", "justfile", "setup:\n    "),
        (
            "task setup",
            "Taskfile.yml",
            "tasks:\n  setup:\n    cmds:\n      - ",
        ),
    ] {
        unhashable_only_when_written(&runs(&[command]), |text| {
            vec![(file, format!("{recipe}{}", text.trim_end()))]
        });
    }
    // A package.json script that runs a file that writes it.
    unhashable_only_when_written(&runs(&["npm run setup"]), |text| {
        vec![
            (
                "package.json",
                "{\"scripts\": {\"setup\": \"sh tools/setup.sh\"}}\n".into(),
            ),
            ("tools/setup.sh", text.into()),
        ]
    });
}

const ACTION: &str = "          - uses: ./.github/actions/setup\n";

#[test]
fn a_local_action_whichever_comes_first() {
    // The action's own step writes it, or runs a script that does; a later step runs make.
    let steps = format!("{ACTION}          - run: make\n");
    unhashable_only_when_written(&steps, |text| {
        vec![(
            ".github/actions/setup/action.yml",
            format!(
                "runs:\n  using: composite\n  steps:\n    - run: {}\n      shell: bash\n",
                text.trim_end().replace('"', "'")
            ),
        )]
    });
    unhashable_only_when_written(&steps, |text| {
        vec![
            (
                ".github/actions/setup/action.yml",
                "runs:\n  using: composite\n  steps:\n    - run: sh tools/setup.sh\n      shell: bash\n".into(),
            ),
            ("tools/setup.sh", text.into()),
        ]
    });
    // A script writes it first; then an action runs make.
    let steps = format!("          - run: sh tools/setup.sh\n{ACTION}");
    unhashable_only_when_written(&steps, |text| {
        vec![
            ("tools/setup.sh", text.into()),
            (
                ".github/actions/setup/action.yml",
                "runs:\n  using: composite\n  steps:\n    - run: make\n      shell: bash\n".into(),
            ),
        ]
    });
}
