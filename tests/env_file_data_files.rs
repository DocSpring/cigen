//! A data file (`CHANGES`, a `.patch`, a `.txt`) that a text names without running it is
//! searched for the environment files' names, but what it names isn't followed, as #780 does for
//! a Markdown file. A later step runs `make`, and `bin/make` is the program a `$GITHUB_PATH`
//! write would put first: editing it moves the hash only when the search found the writer.
//!
//! A file counts as a program, and is followed from any mention, when git records it as
//! executable, when it starts with `#!`, when it has a script's extension, or when it is a task
//! runner's file. A shell script's lines that aren't comments run what they name (a data file
//! copied there may be run later), as does a line with a word that may run it in a file of code.

mod support;

use support::fixture_repo::FixtureRepo;

const WRITER: &str = "echo \"$PWD/bin\" >> \"$GITHUB_PATH\"\n";

/// A job whose first step is `first` and whose second runs `make`, with `tools/w.sh` the writer.
fn repo(first: &str, files: &[(&str, &str)]) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!(
                "image: ubuntu-latest\ninputs: ['src/**']\nsteps:\n  - run: {}\n  - run: make\n",
                serde_json::to_string(first).unwrap()
            ),
        )
        .write("src/lib.rs", "pub fn one() {}\n")
        .write("tools/w.sh", WRITER)
        .write("bin/make", "#!/bin/sh\necho not make\n");
    for (path, text) in files {
        repo.write(path, text);
    }
    repo
}

fn hash(repo: &FixtureRepo) -> String {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// Whether the search reached the writer: editing `bin/make` moves the hash.
fn reached(repo: FixtureRepo) -> bool {
    repo.commit("a job");
    let before = hash(&repo);
    repo.write("bin/make", "#!/bin/sh\necho changed\n");
    repo.commit("an edit");
    before != hash(&repo)
}

fn follows(first: &str, files: &[(&str, &str)]) -> bool {
    reached(repo(first, files))
}

const LEADS: &str = "Fixed in tools/w.sh\n";
const DOC: &str = "\"\"\"Rebuilds on changes. See CHANGES for more\"\"\"\nprint(1)\n";

#[test]
fn a_data_file_a_text_only_names_isnt_followed() {
    let rows = [
        // A docstring's word names the changelog.
        (
            "python3 tools/a.py",
            vec![("tools/a.py", DOC), ("CHANGES", LEADS)],
        ),
        // A JavaScript string.
        (
            "node tools/a.mjs",
            vec![
                ("tools/a.mjs", "console.log('see notes.txt')\n"),
                ("notes.txt", LEADS),
            ],
        ),
        // A config file no tool runs commands from.
        (
            "python3 tools/a.py",
            vec![
                (
                    "tools/a.py",
                    "\"\"\"Reads config/settings.yaml\"\"\"\nprint(1)\n",
                ),
                ("config/settings.yaml", "hook: tools/b.sh\n"),
                ("tools/b.sh", "sh tools/w.sh\n"),
            ],
        ),
        // A code owners file, where GitHub reads it.
        (
            "python3 tools/a.py",
            vec![
                (
                    "tools/a.py",
                    "\"\"\"Owners are in .github/CODEOWNERS\"\"\"\nprint(1)\n",
                ),
                (".github/CODEOWNERS", "tools/w.sh @ci-team\n"),
            ],
        ),
        // A shell script's comment.
        (
            "sh tools/a.sh",
            vec![
                ("tools/a.sh", "# see notes.txt\necho hi\n"),
                ("notes.txt", LEADS),
            ],
        ),
        // A patch file under `patchedDependencies`.
        (
            "pnpm install",
            vec![
                ("package.json", "{\"name\": \"x\"}\n"),
                (
                    "pnpm-workspace.yaml",
                    "packages:\n  - web\npatchedDependencies:\n  left-pad@1.0.0: patches/left-pad.patch\n",
                ),
                (
                    "patches/left-pad.patch",
                    "--- a/index.js\n+++ b/index.js\n+// see tools/w.sh\n",
                ),
            ],
        ),
    ];
    let wrong: Vec<_> = (rows.iter())
        .filter(|(first, files)| follows(first, files))
        .collect();
    assert!(wrong.is_empty(), "followed: {wrong:?}");
}

/// A data file that names an environment file itself still counts, wherever it's named.
#[test]
fn a_mentioned_data_file_that_names_one_still_counts() {
    assert!(follows(
        "python3 tools/a.py",
        &[("tools/a.py", DOC), ("CHANGES", WRITER)]
    ));
}

#[test]
fn programs_are_followed_from_a_mention() {
    let run = "sh tools/w.sh\n";
    let mention = "\"\"\"See tools/run.txt for more\"\"\"\nprint(1)\n";
    // A `#!` line on a data-looking name, without the executable bit.
    assert!(follows(
        "python3 tools/a.py",
        &[
            ("tools/a.py", mention),
            ("tools/run.txt", &format!("#!/bin/sh\n{run}"))
        ]
    ));
    // A task runner's file.
    assert!(follows(
        "python3 tools/a.py",
        &[
            (
                "tools/a.py",
                "\"\"\"See the Makefile for more\"\"\"\nprint(1)\n"
            ),
            ("Makefile", &format!("all:\n\t{run}")),
        ]
    ));
    // A script's extension, on a script that only leads to the writer.
    assert!(follows(
        "python3 tools/a.py",
        &[
            (
                "tools/a.py",
                "\"\"\"See tools/b.sh for more\"\"\"\nprint(1)\n"
            ),
            ("tools/b.sh", run),
        ]
    ));
}

/// Data is a list: a script type, or a config file that runs commands, is followed from a
/// mention whatever its name.
#[test]
fn script_types_and_configs_that_run_commands_are_followed() {
    let leads = "sh tools/w.sh\n";
    let mention = |file: &str| format!("\"\"\"See {file} for more\"\"\"\nprint(1)\n");
    let hook = "repos:\n  - repo: local\n    hooks:\n      - id: env\n        name: env\n        entry: tools/b.sh\n        language: system\n";
    let rows: Vec<(String, Vec<(&str, &str)>)> = vec![
        (
            mention(".pre-commit-config.yaml"),
            vec![(".pre-commit-config.yaml", hook), ("tools/b.sh", leads)],
        ),
        (mention("tools/run.bat"), vec![("tools/run.bat", leads)]),
        (mention("tools/run.zsh"), vec![("tools/run.zsh", leads)]),
        (mention("tools/run.qq"), vec![("tools/run.qq", leads)]),
        (
            mention("lefthook.yml"),
            vec![
                (
                    "lefthook.yml",
                    "pre-commit:\n  commands:\n    env:\n      run: tools/b.sh\n",
                ),
                ("tools/b.sh", leads),
            ],
        ),
    ];
    let wrong: Vec<_> = (rows.iter())
        .filter(|(text, files)| {
            let mut all = files.clone();
            all.push(("tools/a.py", text.as_str()));
            !follows("python3 tools/a.py", &all)
        })
        .map(|(_, files)| files[0].0)
        .collect();
    assert!(wrong.is_empty(), "not followed: {wrong:?}");
}

/// Git records the file as executable: a data-looking name (`.txt`) may still be run.
#[test]
fn an_executable_file_is_a_program() {
    let repo = repo(
        "python3 tools/a.py",
        &[
            (
                "tools/a.py",
                "\"\"\"See tools/run.txt for more\"\"\"\nprint(1)\n",
            ),
            ("tools/run.txt", "sh tools/w.sh\n"),
        ],
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let path = repo.path().join("tools/run.txt");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    assert!(reached(repo));
}

#[test]
fn a_data_file_a_text_may_run_is_followed() {
    let rows = [
        // Any line of a shell script that isn't a comment.
        (
            "sh tools/a.sh",
            vec![("tools/a.sh", "cp ci/env /tmp/env\n"), ("ci/env", LEADS)],
        ),
        (
            "sh tools/a.sh",
            vec![("tools/a.sh", ". ci/env\n"), ("ci/env", LEADS)],
        ),
        // A run word on the line, in a file of code.
        (
            "python3 tools/a.py",
            vec![("tools/a.py", "CMD = 'bash ci/env'\n"), ("ci/env", LEADS)],
        ),
        // A file of code that may run what it reads.
        (
            "python3 tools/a.py",
            vec![
                ("tools/a.py", "import subprocess\nNOTES = 'ci/env'\n"),
                ("ci/env", LEADS),
            ],
        ),
        // A `pnpm-workspace.yaml` key cigen doesn't know as data.
        (
            "pnpm install",
            vec![
                ("package.json", "{\"name\": \"x\"}\n"),
                ("pnpm-workspace.yaml", "pnpmfile: ci/hooks\n"),
                ("ci/hooks", LEADS),
            ],
        ),
    ];
    let wrong: Vec<_> = (rows.iter())
        .filter(|(first, files)| !follows(first, files))
        .collect();
    assert!(wrong.is_empty(), "not followed: {wrong:?}");
}
