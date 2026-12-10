//! Round 4 of #556's review: a file inside a submodule is one cigen can't read (git lists only
//! the submodule), so a script that runs one may write an environment file; and a directory a
//! nested file moves into (`cd sub; sh ../tools/b.sh`) is where the scripts it runs next find
//! their task runner's files, all the way down the chain.

mod support;

use support::fixture_repo::FixtureRepo;

const WRITES: &str = "echo \"$PWD/bin\" >> \"$GITHUB_PATH\"\n";
const MAKE_WRITES: &str = "s:\n\techo x >> $$GITHUB_PATH\n";
const MAKE_QUIET: &str = "s:\n\techo x\n";

/// A repository whose job `test` runs `steps`, then `make` (`bin/make`, which a write to
/// `$GITHUB_PATH` may replace), with `files`.
fn repo(steps: &[&str], files: &[(&str, &str)]) -> FixtureRepo {
    let steps: String = (steps.iter().chain(["make"].iter()))
        .map(|command| format!("          - run: {command}\n"))
        .collect();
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
    repo
}

/// Whether `test` in `repo` hashes differently twice on one commit: it always runs.
fn always_runs(repo: &FixtureRepo) -> bool {
    let hash = || {
        let output = (support::cigen().current_dir(repo.path()))
            .args(["hash", "--job", "test"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        output.stdout
    };
    hash() != hash()
}

/// [`repo`], committed, and whether its job always runs.
fn runs(steps: &[&str], files: &[(&str, &str)]) -> bool {
    let repo = repo(steps, files);
    repo.commit("a job");
    always_runs(&repo)
}

/// [`repo`] with the submodule `vendor/lib`, whose `setup.sh` writes an environment file and
/// `run.sh` runs it, committed.
fn with_submodule(steps: &[&str], files: &[(&str, &str)]) -> FixtureRepo {
    let sub = FixtureRepo::new();
    sub.write("setup.sh", WRITES)
        .write("run.sh", "sh setup.sh\n");
    sub.commit("a");
    let repo = repo(steps, files);
    let url = sub.path().to_string_lossy().into_owned();
    let add = [
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "add",
        "--quiet",
    ];
    repo.git_output(&[&add[..], &[url.as_str(), "vendor/lib"]].concat());
    repo.commit("a job");
    repo
}

#[test]
fn a_script_inside_a_submodule_may_write_one() {
    let nested = with_submodule(
        &["sh tools/x.sh"],
        &[("tools/x.sh", "sh vendor/lib/setup.sh\n")],
    );
    assert!(always_runs(&nested), "a nested script runs one");
    let step = with_submodule(&["sh vendor/lib/run.sh"], &[]);
    assert!(always_runs(&step), "the step runs one, which runs another");
    support::submodule::deinit_path(&nested, "vendor/lib");
    assert!(always_runs(&nested), "not checked out");
    let moved = with_submodule(
        &["sh tools/x.sh"],
        &[("tools/x.sh", "cd vendor/lib && sh setup.sh\n")],
    );
    assert!(always_runs(&moved), "a nested script moves into one");
    // A tracked link to the submodule leads inside it too.
    let linked = with_submodule(&["sh tools/x.sh"], &[("tools/x.sh", "sh libs/setup.sh\n")]);
    std::os::unix::fs::symlink("vendor/lib", linked.path().join("libs")).unwrap();
    linked.commit("a link to the submodule");
    assert!(always_runs(&linked), "through a tracked link");
    let quiet = with_submodule(&["sh tools/x.sh"], &[("tools/x.sh", "echo vendor/lib\n")]);
    assert!(
        !always_runs(&quiet),
        "only the submodule's directory is named"
    );
}

#[test]
fn a_move_in_a_nested_file_reaches_the_scripts_it_runs() {
    for (what, steps, files) in [
        (
            "cd in a script",
            "sh tools/a.sh",
            vec![
                ("tools/a.sh", "cd sub; sh ../tools/b.sh\n"),
                ("tools/b.sh", "make s\n"),
            ],
        ),
        (
            "cd in a script, then a script beside the Makefile",
            "sh tools/a.sh",
            vec![
                ("tools/a.sh", "cd sub; sh ../tools/b.sh\n"),
                ("tools/b.sh", "./c.sh\n"),
            ],
        ),
        (
            "cd in a Makefile recipe",
            "make t",
            vec![
                ("Makefile", "t:\n\tcd sub && sh ../tools/b.sh\n"),
                ("tools/b.sh", "make s\n"),
            ],
        ),
        (
            "cd in a package.json script",
            "npm run s",
            vec![
                (
                    "package.json",
                    r#"{"scripts": {"s": "cd sub && sh ../tools/n.sh"}}"#,
                ),
                ("tools/n.sh", "make s\n"),
            ],
        ),
        (
            "cd in a local action's step",
            "echo first\n          - uses: ./.github/actions/setup",
            vec![
                (
                    ".github/actions/setup/action.yml",
                    "runs:\n  using: composite\n  steps:\n    - run: cd sub && sh ../tools/b.sh\n      shell: bash\n",
                ),
                ("tools/b.sh", "make s\n"),
            ],
        ),
        (
            "uv --directory in a script",
            "sh tools/a.sh",
            vec![
                ("tools/a.sh", "uv run --directory=sub sh ../tools/b.sh\n"),
                ("tools/b.sh", "make s\n"),
            ],
        ),
        (
            "env --chdir in a script",
            "sh tools/a.sh",
            vec![
                ("tools/a.sh", "env --chdir sub sh ../tools/b.sh\n"),
                ("tools/b.sh", "make s\n"),
            ],
        ),
        (
            "cd with options in a script",
            "sh tools/a.sh",
            vec![
                ("tools/a.sh", "cd -P sub; cd -- .; sh ../tools/b.sh\n"),
                ("tools/b.sh", "make s\n"),
            ],
        ),
        (
            "make -C in a script",
            "sh tools/a.sh",
            vec![("tools/a.sh", "make -C sub s\n")],
        ),
    ] {
        let mut writes = files.clone();
        writes.extend([("sub/Makefile", MAKE_WRITES), ("sub/c.sh", WRITES)]);
        assert!(runs(&[steps], &writes), "{what}: should always run");
        let mut quiet = files;
        quiet.extend([("sub/Makefile", MAKE_QUIET), ("sub/c.sh", "echo c\n")]);
        assert!(!runs(&[steps], &quiet), "{what}: quiet files should skip");
    }
}

#[test]
fn a_move_to_a_computed_directory_may_write_one() {
    let quiet = [("tools/b.sh", "make s\n"), ("sub/Makefile", MAKE_QUIET)];
    for (what, steps, file) in [
        (
            "cd \"$D\"",
            "sh tools/a.sh",
            ("tools/a.sh", "D=$(echo sub); cd \"$D\"; sh ../tools/b.sh\n"),
        ),
        (
            "cd ${D}",
            "sh tools/a.sh",
            ("tools/a.sh", "cd ${D}; sh ../tools/b.sh\n"),
        ),
        (
            "cd to a command substitution",
            "sh tools/a.sh",
            (
                "tools/a.sh",
                "cd \"$(git rev-parse --show-toplevel)/sub\" && sh ../tools/b.sh\n",
            ),
        ),
        (
            "cd to a variable the script gives a literal value",
            "sh tools/a.sh",
            (
                "tools/a.sh",
                "[ -n \"$D\" ] || D=sub; cd \"$D\"; sh ../tools/b.sh\n",
            ),
        ),
        (
            "cd to a command substitution in the step itself",
            "cd \"$(git rev-parse --show-toplevel)/sub\" && sh ../tools/b.sh",
            ("tools/a.sh", "true\n"),
        ),
        (
            "a computed --chdir for a program off the list",
            "sh tools/a.sh",
            (
                "tools/a.sh",
                "start-stop-daemon --start --chdir \"$D\" --startas /bin/sh -- ../tools/b.sh\n",
            ),
        ),
        (
            "$INIT_CWD in a shell script",
            "sh tools/a.sh",
            ("tools/a.sh", "cd \"$INIT_CWD/sub\" && sh ../tools/b.sh\n"),
        ),
        (
            "cd to a home directory",
            "sh tools/a.sh",
            ("tools/a.sh", "cd ~/work/sub && sh ../tools/b.sh\n"),
        ),
        (
            "cd in a loop",
            "sh tools/a.sh",
            (
                "tools/a.sh",
                "for d in sub; do (cd \"$d\" && sh ../tools/b.sh); done\n",
            ),
        ),
        (
            "cd $(SUBDIR) in a Makefile recipe",
            "make t",
            (
                "Makefile",
                "SUBDIR = sub\nt:\n\tcd $(SUBDIR) && sh ../tools/b.sh\n",
            ),
        ),
    ] {
        let mut files = quiet.to_vec();
        files.push(file);
        assert!(runs(&[steps], &files), "{what}: should always run");
    }
}
