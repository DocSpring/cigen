//! #606: a `${{ matrix.<key> }}` that only GitHub's `include:` entries set is read once with
//! each value they give it, and empty where a combination doesn't set it. The files a value
//! names count, so a change to one moves the job's hash.

mod support;

use support::fixture_repo::FixtureRepo;

fn repo(matrix: &str, run: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!(
                "image: ubuntu-latest\ninputs: ['src/**']\ngithub:\n  strategy:\n    matrix:\n\
                 {matrix}steps:\n  - name: Test\n    run: {run}\n"
            ),
        )
        .write("src/test.sh", "echo test \"$@\"\n")
        .write("scripts/unit.sh", "echo unit\n")
        .write("scripts/e2e.sh", "echo e2e\n");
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

/// The issue's case: an argument each entry gives, one of them empty.
#[test]
fn an_argument_only_include_entries_give_is_read() {
    let repo = repo(
        "      include:\n        - { name: plain, extra-args: '' }\n        - { name: custom, extra-args: --custom }\n",
        "sh src/test.sh ${{ matrix.extra-args }}",
    );
    repo.try_generate().unwrap();
}

/// A script an include entry names is hashed, though it's outside the job's inputs.
#[test]
fn a_script_an_include_entry_names_moves_the_hash() {
    let repo = repo(
        "      include:\n        - { suite: unit }\n        - { suite: e2e }\n",
        "sh scripts/${{ matrix.suite }}.sh",
    );
    repo.try_generate().unwrap();
    let before = hash(&repo);
    repo.write("scripts/e2e.sh", "echo e2e changed\n");
    repo.commit("change e2e");
    assert_ne!(before, hash(&repo));
}

/// A value that isn't a plain word still leaves the expression, which is refused.
#[test]
fn a_value_that_isnt_plain_is_still_refused() {
    let repo = repo(
        "      include:\n        - { args: '' }\n        - { args: '$(cat x)' }\n",
        "sh src/test.sh ${{ matrix.args }}",
    );
    let error = repo.try_generate().unwrap_err();
    assert!(error.contains("an expression other than"), "{error}");
}

/// Whether `repo`'s step is refused, or its job hashes every file: a change outside the job's
/// inputs and anything the step names moves its hash.
fn refused_or_hashes_every_file(repo: &FixtureRepo) -> bool {
    if repo.try_generate().is_err() {
        return true;
    }
    let before = hash(repo);
    repo.write("unrelated.txt", "changed\n");
    repo.commit("an unrelated file");
    before != hash(repo)
}

/// An empty value turns `cd ${{ matrix.dir }}` into a bare `cd`, which goes to `$HOME`, and the
/// quoted form into `cd ""`: the step is never read as if it only went into `sub`.
#[test]
fn an_empty_directory_never_narrows_to_the_others() {
    for run in [
        "cd ${{ matrix.dir }} && make",
        "cd \"${{ matrix.dir }}\" && make",
    ] {
        let repo = repo(
            "      include:\n        - { dir: '' }\n        - { dir: sub }\n",
            run,
        );
        repo.write("sub/Makefile", "all:\n\techo sub\n");
        repo.commit("sub");
        assert!(refused_or_hashes_every_file(&repo), "{run}");
    }
}

/// An empty value turns `${{ matrix.tool }} build` into `build`, a program `PATH` finds, which
/// cigen reads as it reads `run: build`: the job skips on its inputs, as with that step.
#[test]
fn an_empty_program_runs_the_next_word_as_written() {
    for run in ["${{ matrix.tool }} build", "build"] {
        let repo = repo(
            "      include:\n        - { tool: '' }\n        - { tool: cargo }\n",
            run,
        );
        repo.try_generate().unwrap();
    }
}
