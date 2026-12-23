//! #570: ways a task runner or a script reaches more files that the environment-file search
//! couldn't name, each a false skip before. A later step runs `make`, and `bin/make` is the
//! program a `$GITHUB_PATH` write would put first. Where the search can't name what a construct
//! reaches it fails closed, so the job always runs. A name in another letter case is followed,
//! as is a variable written in lower case.

mod support;

use support::fixture_repo::FixtureRepo;

const WRITES: &str = "echo \"$PWD/bin\" >> \"$GITHUB_PATH\"";

fn repo(image: &str, first: &str, files: &[(&str, &str)]) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!(
                "image: {image}\ninputs: ['src/**']\nsteps:\n  - run: {}\n  - run: make\n",
                serde_json::to_string(first).unwrap()
            ),
        )
        .write("src/lib.rs", "pub fn one() {}\n")
        .write("bin/make", "#!/bin/sh\necho not make\n");
    for (path, text) in files {
        repo.write(path, text);
    }
    repo.commit("a job");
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

/// Whether editing `bin/make` moves the job's hash.
fn bin_make_moves(repo: &FixtureRepo) -> bool {
    let before = hash(repo);
    repo.write("bin/make", "#!/bin/sh\necho changed\n");
    repo.commit("an edit");
    before != hash(repo)
}

fn moves_on(image: &str, first: &str, files: &[(&str, &str)]) -> bool {
    bin_make_moves(&repo(image, first, files))
}

fn moves(first: &str, files: &[(&str, &str)]) -> bool {
    moves_on("ubuntu-latest", first, files)
}

#[test]
fn makes_own_reach() {
    let writer = format!("s:\n\t{}\n", WRITES.replace('$', "$$"));
    for makefile in ["include $(wildcard mk/*.mk)\n", "-include mk/*.mk\n"] {
        assert!(
            moves("make s", &[("Makefile", makefile), ("mk/a.mk", &writer)]),
            "{makefile}"
        );
    }
    let sub = "s:\n\t$(MAKE) -C sub s\n";
    assert!(moves(
        "make s",
        &[("Makefile", sub), ("sub/Makefile", &writer)]
    ));
}

#[test]
fn a_scripts_own_directory_in_other_spellings() {
    let writer = format!("{WRITES}\n");
    for (script, b) in [
        ("sh \"$(dirname -- \"$0\")/b.sh\"\n", "tools/b.sh"),
        (
            "sh \"$(dirname \"$(readlink -f \"$0\")\")/b.sh\"\n",
            "tools/b.sh",
        ),
        ("pushd \"${0%/*}/../scripts\"; sh b.sh\n", "scripts/b.sh"),
        (". \"${D}/env\"\n", "tools/env"),
        (". \"`pwd`/tools/env\"\n", "tools/env"),
        (
            "source `git rev-parse --show-toplevel`/tools/env\n",
            "tools/env",
        ),
        // The own path through a variable, in zsh's spelling, and through `BASH_SOURCE`.
        (
            "me=\"$0\"\nd=$(dirname \"$me\")\nsh \"$d/b.sh\"\n",
            "tools/b.sh",
        ),
        ("sh \"${0:A:h}/b.sh\"\n", "tools/b.sh"),
        ("x=${BASH_SOURCE[0]}\nsh \"${x%/*}/b.sh\"\n", "tools/b.sh"),
        // A quoted name with a space, in a script the step runs.
        ("sh \"tools/my setup.sh\"\n", "tools/my setup.sh"),
    ] {
        assert!(
            moves("sh tools/a.sh", &[("tools/a.sh", script), (b, &writer)]),
            "{script}"
        );
    }
    // A usage message names `$0` without leading anywhere, and a script that runs itself leads
    // only to itself: the hash is stable.
    let usage = "echo \"usage: $0 <dir>\"\nprintf '%s: bad\\n' \"$0\" >&2\nsh \"$0\" sub\n";
    assert!(!moves(
        "sh tools/a.sh",
        &[("tools/a.sh", usage), ("tools/b.sh", &writer)]
    ));
}

/// The step's own text sources a file by a variable it sets. The strict reader knows a literal
/// `D` and reads the sourced file in place (#604); it refuses a computed one.
#[test]
fn a_step_sources_by_its_own_variable() {
    let writer = format!("{WRITES}\n");
    for first in ["D=tools; . \"$D/env\"", "D=$(pwd)/tools; . \"$D/env\""] {
        assert!(moves(first, &[("tools/env", &writer)]), "{first}");
    }
}

#[test]
fn a_run_across_workspaces() {
    let package = "{\"name\":\"a\",\"scripts\":{\"setup\":\"echo x >> $GITHUB_PATH\"}}\n";
    let root = "{\"name\":\"r\",\"private\":true,\"workspaces\":[\"packages/*\"]}\n";
    let workspace = "packages:\n  - packages/*\n";
    for first in [
        "pnpm -r run setup",
        "npm run setup --workspaces",
        "yarn workspaces foreach run setup",
        "npx turbo run setup",
        "turbo run setup",
        "nx run-many -t setup",
        "npx lerna run setup",
        "lerna run setup",
        "turbo build",
        "npx nx build a",
        "pnpm exec turbo setup",
        "env CI=1 nx build a",
        "sudo turbo build",
        "time lerna exec x",
        "echo a | xargs nx build",
    ] {
        let files = [
            ("packages/a/package.json", package),
            ("package.json", root),
            ("pnpm-workspace.yaml", workspace),
        ];
        // A runner `npx` fetches is refused for that alone; the rest always run.
        let repo = repo("ubuntu-latest", first, &files);
        if repo.try_generate().is_ok() {
            assert!(bin_make_moves(&repo), "{first}");
        }
    }
}

#[test]
fn other_runners() {
    let writer = format!("s:\n    {WRITES}\n");
    assert!(moves(
        "just ci::s",
        &[("justfile", "mod ci\n"), ("ci.just", &writer)]
    ));
    let task = "task :s do\n  sh 'echo x >> $GITHUB_PATH'\nend\n";
    assert!(moves(
        "rake s",
        &[
            ("Rakefile", "Dir['tasks/*.rb'].each { |f| load f }\n"),
            ("tasks/a.rb", task)
        ]
    ));
}

/// Followed, not refused: with no write, the hash is stable.
#[test]
fn a_name_in_another_case_and_a_lower_case_variable() {
    let writer = format!("{WRITES}\n");
    let plain = "echo plain\n";
    for (image, first, files) in [
        (
            "windows-latest",
            "python tools/w.py",
            vec![(
                "tools/w.py",
                "import os\nopen(os.environ['github_path'], 'a').write('bin')\n",
            )],
        ),
        (
            "macos-latest",
            "sh tools/a.sh",
            vec![
                ("tools/a.sh", "sh tools/B.sh\n"),
                ("tools/b.sh", writer.as_str()),
            ],
        ),
        // git tracks both names; a macOS checkout holds one of them.
        (
            "macos-latest",
            "sh tools/a.sh",
            vec![
                ("tools/a.sh", "sh tools/B.sh\n"),
                ("tools/B.sh", "echo plain\n"),
                ("tools/b.sh", writer.as_str()),
            ],
        ),
    ] {
        assert!(moves_on(image, first, &files), "{first}");
        let quiet: Vec<(&str, &str)> = (files.iter())
            .map(
                |(path, text)| match text.contains("github_path") || text.contains("GITHUB") {
                    true => (*path, plain),
                    false => (*path, *text),
                },
            )
            .collect();
        assert!(!moves_on(image, first, &quiet), "{first}: no write");
    }
}

/// A line that names one file in its own case and another in a different case: Windows reads
/// `github_path` as `GITHUB_PATH`, so the line writes a file the step grammar didn't read.
#[test]
fn a_line_with_both_cases() {
    let script = "echo A=1 >> \"$GITHUB_ENV\"; echo B=2 >> \"$github_path\"\n";
    assert!(moves_on(
        "windows-latest",
        "bash tools/w.sh",
        &[("tools/w.sh", script)]
    ));
}
