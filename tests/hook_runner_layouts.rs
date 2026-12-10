//! Round 2 of #558's review: a git hook runner feature cigen doesn't model makes the job always
//! run however it's written (a lefthook key in a flow mapping, JSON on one line, a TOML inline
//! table; a `cd` inside `if` or after `time`; prek settings in any `pyproject.toml` or
//! `Cargo.toml`; `j178/prek-action`), a config's commands are read as a step's, and a runner a
//! matrix value names is read.

mod support;

use support::fixture_repo::FixtureRepo;

const PRE_COMMIT: &str = "repos:\n  - repo: local\n    hooks:\n      - id: lint\n        name: lint\n        \
                          entry: tools/lint.sh\n        language: script\n";

/// A job with `job` (its keys, from `steps:` on) and `files`, committed.
fn repo(job: &str, files: &[(&str, &str)]) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
             inputs: ['src/**']\n{job}"
        ),
    )
    .write("src/lib.rs", "pub fn one() {}\n")
    .write("tools/lint.sh", "echo lint\n");
    for (path, text) in files {
        repo.write(path, text);
    }
    repo.commit("a job");
    repo
}

fn hash(repo: &FixtureRepo) -> String {
    let output = (support::cigen().current_dir(repo.path()))
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// A job of one `run:` step.
fn run(command: &str) -> String {
    format!("        steps:\n          - run: {command}\n")
}

fn always_runs(job: &str, files: &[(&str, &str)]) -> bool {
    let repo = repo(job, files);
    hash(&repo) != hash(&repo)
}

#[test]
fn a_lefthook_key_in_any_layout_always_runs() {
    let lefthook = run("lefthook run pre-commit");
    for (what, name, text) in [
        (
            "JSON on one line",
            "lefthook.json",
            r#"{"pre-commit": {"commands": {"a": {"root": "web/", "run": "true"}}}}"#,
        ),
        (
            "YAML flow",
            "lefthook.yml",
            "pre-commit: {commands: {a: {root: web/, run: 'true'}}}\n",
        ),
        (
            "TOML inline",
            "lefthook.toml",
            "[pre-commit.commands]\na = { root = \"web/\", run = \"true\" }\n",
        ),
        (
            "YAML flow extends",
            "lefthook.yml",
            "{extends: [ci/more.yml]}\n",
        ),
        (
            "JSON source_dir",
            "lefthook.json",
            r#"{"source_dir": "hooks/"}"#,
        ),
        ("YAML explicit key", "lefthook.yml", "? root\n: web/\n"),
        (
            "an escape",
            "lefthook.json",
            r#"{"pre-commit": {"commands": {"a": {"ro\u006ft": "web/"}}}}"#,
        ),
    ] {
        assert!(always_runs(&lefthook, &[(name, text)]), "{what}: skips");
    }
}

#[test]
fn what_else_cigen_doesnt_model_always_runs() {
    let pc = (".pre-commit-config.yaml", PRE_COMMIT);
    let sub = ("sub/x.txt", "x\n");
    let lefthook = |run: &'static str| ("lefthook.yml", run);
    for (what, job, files) in [
        (
            "cd inside if",
            run("if true; then cd sub; fi; pre-commit run"),
            vec![pc, sub],
        ),
        ("time cd", run("time cd sub; pre-commit run"), vec![pc, sub]),
        (
            "env --chdir",
            run("env --chdir=sub pre-commit run"),
            vec![pc, sub],
        ),
        (
            "root Cargo.toml",
            run("prek run"),
            vec![pc, ("Cargo.toml", "[package.metadata.prek]\nrepos = []\n")],
        ),
        (
            "nested pyproject.toml",
            run("prek run"),
            vec![pc, ("web/pyproject.toml", "[tool.prek]\n")],
        ),
        (
            "nested Cargo.toml",
            run("prek run"),
            vec![pc, ("web/Cargo.toml", "[package.metadata.prek]\n")],
        ),
        (
            "j178/prek-action",
            "        steps:\n          - uses: j178/prek-action@v1\n".into(),
            vec![pc],
        ),
        (
            "a lefthook command with a computed name",
            run("lefthook run pre-commit"),
            vec![lefthook(
                "pre-commit:\n  commands:\n    a:\n      run: sh $(ls tools/*.sh)\n",
            )],
        ),
        (
            "a pre-commit entry with a loop",
            run("pre-commit run"),
            vec![(
                ".pre-commit-config.yaml",
                "repos:\n  - repo: local\n    hooks:\n      - id: a\n        name: a\n        \
                 entry: bash -c 'for f in tools/*.sh; do sh \"$f\"; done'\n        language: system\n",
            )],
        ),
        (
            "a runner a config runs",
            run("lefthook run pre-commit"),
            vec![
                pc,
                lefthook("pre-commit:\n  commands:\n    a:\n      run: pre-commit run\n"),
            ],
        ),
        (
            "a lefthook config cigen can't parse",
            run("lefthook run pre-commit"),
            vec![lefthook("a: [\n")],
        ),
    ] {
        assert!(always_runs(&job, &files), "{what}: skips");
    }
}

/// `${{ matrix.tool }}` takes each value: pre-commit's config and what it names are inputs.
#[test]
fn a_runner_a_matrix_names_is_read() {
    let job = "        github:\n          strategy:\n            matrix:\n              tool: [pre-commit, prek]\n        \
               steps:\n          - run: ${{ matrix.tool }} run --all-files\n";
    for edited in [".pre-commit-config.yaml", "tools/lint.sh"] {
        let repo = repo(job, &[(".pre-commit-config.yaml", PRE_COMMIT)]);
        let before = hash(&repo);
        assert_eq!(before, hash(&repo), "always runs");
        let path = repo.path().join(edited);
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, format!("{text}\n# edited\n")).unwrap();
        repo.commit("an edit");
        assert_ne!(before, hash(&repo), "editing {edited} left the hash");
    }
}

/// A command a config runs counts what it names, read as a step's: lefthook's templates name no
/// file, and a local hook's `args` are read with its `entry`.
#[test]
fn a_configs_commands_are_read_as_a_steps() {
    let lefthook = "pre-commit:\n  commands:\n    a:\n      run: sh tools/a.sh {staged_files}\n";
    let pre_commit = "repos:\n  - repo: local\n    hooks:\n      - id: a\n        name: a\n        \
                      entry: sh\n        args: [tools/b.sh]\n        language: system\n";
    for (command, config, text, edited) in [
        (
            "lefthook run pre-commit",
            "lefthook.yml",
            lefthook,
            "tools/a.sh",
        ),
        (
            "pre-commit run",
            ".pre-commit-config.yaml",
            pre_commit,
            "tools/b.sh",
        ),
    ] {
        let repo = repo(
            &run(command),
            &[
                (config, text),
                ("tools/a.sh", "echo a\n"),
                ("tools/b.sh", "echo b\n"),
            ],
        );
        let before = hash(&repo);
        assert_eq!(before, hash(&repo), "{command}: always runs");
        std::fs::write(repo.path().join(edited), "echo edited\n").unwrap();
        repo.commit("an edit");
        assert_ne!(
            before,
            hash(&repo),
            "{command}: editing {edited} left the hash"
        );
    }
}
