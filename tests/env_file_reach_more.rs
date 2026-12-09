//! #529, round 1 of #556's review: environment-file writes the first search lost. A file deep
//! in a chain, or reached first at the old depth limit; a task runner a nested script runs (`cd
//! sub; make`, `npm run`); a script by its own directory (`$(dirname "$0")/b.sh`,
//! `$GITHUB_ACTION_PATH`); a nested local action, and one whose later step runs after its own
//! write; `npm --prefix sub` and `-w`; rake's `rakelib` and Rails' `lib/tasks`.

mod support;

use support::fixture_repo::FixtureRepo;

const WRITES: &str = "echo \"$PWD/bin\" >> \"$GITHUB_PATH\"\n";
/// Marks a file written as bytes that aren't UTF-8.
const NOT_TEXT: &str = "<not text>";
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
        if *text == NOT_TEXT {
            repo.write(path, "");
            std::fs::write(repo.path().join(path), [0xff, 0xfe, 0x00]).unwrap();
            continue;
        }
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

/// A script at `path` that runs each of `commands`.
fn script(commands: &[&str]) -> String {
    commands
        .iter()
        .map(|command| format!("{command}\n"))
        .collect()
}

#[test]
fn a_chain_of_any_depth_is_followed() {
    unhashable_only_when_written(&runs(&["sh tools/a.sh"]), |text| {
        vec![
            ("tools/a.sh", script(&["sh tools/b.sh", "sh tools/c.sh"])),
            ("tools/b.sh", script(&["sh tools/c.sh"])),
            ("tools/c.sh", script(&["sh tools/d.sh"])),
            ("tools/d.sh", script(&["sh tools/e.sh"])),
            ("tools/e.sh", script(&["sh tools/f.sh"])),
            ("tools/f.sh", text.into()),
        ]
    });
}

#[test]
fn a_task_runner_a_nested_script_runs() {
    for (command, files) in [
        ("make s", vec![("Makefile", "s:\n\tsh tools/w.sh\n")]),
        (
            "cd sub; make s",
            vec![("sub/Makefile", "s:\n\tsh ../tools/w.sh\n\tsh tools/w.sh\n")],
        ),
        (
            "npm run setup",
            vec![(
                "package.json",
                "{\"scripts\": {\"setup\": \"sh tools/w.sh\"}}\n",
            )],
        ),
        (
            "npm --prefix sub run setup",
            vec![(
                "sub/package.json",
                "{\"scripts\": {\"setup\": \"sh tools/w.sh\"}}\n",
            )],
        ),
        (
            "npm -w packages/a run setup",
            vec![(
                "packages/a/package.json",
                "{\"scripts\": {\"setup\": \"sh tools/w.sh\"}}\n",
            )],
        ),
        (
            "rake s",
            vec![("rakelib/s.rake", "task :s do\n  sh 'tools/w.sh'\nend\n")],
        ),
        (
            "bin/rails setup",
            vec![(
                "lib/tasks/setup.rake",
                "task :setup do\n  sh 'tools/w.sh'\nend\n",
            )],
        ),
        (
            "bin/rake s",
            vec![("Rakefile", "task :s do\n  sh 'tools/w.sh'\nend\n")],
        ),
    ] {
        unhashable_only_when_written(&runs(&["sh tools/a.sh"]), |text| {
            let mut all: Vec<(&'static str, String)> = vec![
                ("tools/a.sh", format!("{command}\n")),
                ("tools/w.sh", text.into()),
            ];
            all.extend(files.iter().map(|(path, body)| (*path, body.to_string())));
            all
        });
    }
    // In the step itself: `npm --prefix`.
    unhashable_only_when_written(&runs(&["npm --prefix sub run setup"]), |text| {
        vec![
            (
                "sub/package.json",
                "{\"scripts\": {\"setup\": \"sh tools/w.sh\"}}\n".into(),
            ),
            ("tools/w.sh", text.into()),
        ]
    });
}

#[test]
fn a_script_by_its_own_directory() {
    for call in [
        "sh \"$(dirname \"$0\")/b.sh\"",
        "source \"${BASH_SOURCE%/*}/b.sh\"",
        "D=\"$(dirname \"$0\")\"\n. \"$D/b.sh\"",
    ] {
        unhashable_only_when_written(&runs(&["sh tools/a.sh"]), |text| {
            vec![
                ("tools/a.sh", format!("{call}\n")),
                ("tools/b.sh", text.into()),
            ]
        });
    }
    // A directory cigen can't see: the job always runs.
    let files = [("tools/a.sh", ". \"$D/b.sh\"\n"), ("tools/b.sh", PLAIN)];
    let steps = runs(&["sh tools/a.sh"]);
    assert_ne!(hash(&steps, &files), hash(&steps, &files));
    // In the step itself the grammar reads such a path: one under a runner directory is fine.
    let steps = runs(&["echo \"$RUNNER_TEMP/setup.sh\""]);
    assert_eq!(hash(&steps, &[]), hash(&steps, &[]));
    // A file a nested script only mentions that isn't text (an image) isn't a write.
    let files = [
        ("tools/a.sh", "cp tools/logo.png out/\n"),
        ("tools/logo.png", NOT_TEXT),
    ];
    let steps = runs(&["sh tools/a.sh"]);
    assert_eq!(hash(&steps, &files), hash(&steps, &files));
    // A path out of the project isn't read.
    let files = [("tools/a.sh", "cat ../notes.txt\n")];
    assert_eq!(hash(&steps, &files), hash(&steps, &files));
}

const ACTION: &str = ".github/actions/setup/action.yml";

fn composite(steps: &[&str]) -> String {
    let steps: String = steps
        .iter()
        .map(|step| format!("    - {step}\n      shell: bash\n"))
        .collect();
    format!("runs:\n  using: composite\n  steps:\n{steps}")
}

#[test]
fn a_local_actions_steps_in_order() {
    let uses = "          - uses: ./.github/actions/setup\n          - run: make\n";
    for call in [
        "run: sh \"$GITHUB_ACTION_PATH/setup.sh\"",
        "run: sh \"${{ github.action_path }}/setup.sh\"",
    ] {
        unhashable_only_when_written(uses, |text| {
            vec![
                (ACTION, composite(&[call])),
                (".github/actions/setup/setup.sh", text.into()),
            ]
        });
    }
    // A nested action that writes.
    unhashable_only_when_written(uses, |text| {
        vec![
            (
                ACTION,
                "runs:\n  using: composite\n  steps:\n    - uses: ./.github/actions/t\n".into(),
            ),
            (
                ".github/actions/t/action.yml",
                composite(&["run: sh tools/w.sh"]),
            ),
            ("tools/w.sh", text.into()),
        ]
    });
    // Its own later step after its write, with nothing after the action.
    let alone = "          - uses: ./.github/actions/setup\n";
    let files = |text: &'static str| {
        vec![
            (ACTION, composite(&["run: sh tools/w.sh", "run: make"])),
            ("tools/w.sh", text.to_string()),
        ]
    };
    let with = |text| {
        let owned = files(text);
        let borrowed: Vec<(&str, &str)> = owned.iter().map(|(p, t)| (*p, t.as_str())).collect();
        hash(alone, &borrowed)
    };
    assert_ne!(with(WRITES), with(WRITES));
    assert_eq!(with(PLAIN), with(PLAIN));
    // A workflow command in the action.
    let add = [(ACTION, composite(&["run: echo \"::add-path::$PWD/bin\""]))];
    let borrowed: Vec<(&str, &str)> = add.iter().map(|(p, t)| (*p, t.as_str())).collect();
    assert_ne!(hash(uses, &borrowed), hash(uses, &borrowed));
}
