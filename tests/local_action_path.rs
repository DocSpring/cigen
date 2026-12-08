//! A local action's own action path (`${{ github.action_path }}`, `$GITHUB_ACTION_PATH`), from
//! the reviews of #169 and #419: only a literal file under it, or one a `..` reaches inside the
//! project, run by a shell, is hashed (#390). Any other use, in any spelling, anywhere in the
//! action, a `cd` to it included, makes the job unhashable, since cigen can't follow where it
//! leads.

mod support;

use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        inputs: [\"src/**\"]\n        steps:\n";

const USES: &str = "          - uses: ./.github/actions/check\n";

/// `cigen hash --job test` in `repo`.
fn hash_in(repo: &FixtureRepo) -> String {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn unhashable(repo: &FixtureRepo, what: &str) {
    assert_ne!(
        hash_in(repo),
        hash_in(repo),
        "{what} must make the job unhashable"
    );
}

/// A composite action with `steps` (YAML list items), used by a job step with `calling` lines,
/// beside a shared script outside it.
fn action_repo(steps: &str, calling: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &format!("{CONFIG}{USES}{calling}"))
        .write("src/lib.rs", "pub fn one() {}\n")
        .write(
            ".github/actions/check/action.yml",
            &format!("runs:\n  using: composite\n  steps:\n{steps}"),
        )
        .write("shared/s.sh", "echo shared\n");
    repo.commit("initial");
    repo
}

/// The action path is the action's own directory (#390): a literal path after it may climb with
/// `..`, in each plain spelling, and what it names is hashed while it stays in the project.
#[test]
fn the_action_path_with_a_parent_component_is_placed() {
    for step in [
        "    - run: sh ${{github.action_path}}/../../../shared/s.sh\n      shell: sh\n",
        "    - run: sh ${{ github.action_path }}/../../../shared/s.sh\n      shell: sh\n",
        // Expressions ignore case.
        "    - run: sh ${{ GitHub.Action_Path }}/../../../shared/s.sh\n      shell: sh\n",
        "    - run: sh $GITHUB_ACTION_PATH/../../../shared/s.sh\n      shell: sh\n",
        "    - run: sh ${GITHUB_ACTION_PATH}/../../../shared/s.sh\n      shell: sh\n",
    ] {
        let repo = action_repo(step, "");
        let before = hash_in(&repo);
        assert_eq!(before, hash_in(&repo), "{step} must hash");
        repo.write("README.md", "unrelated\n");
        repo.commit("unrelated");
        assert_eq!(
            before,
            hash_in(&repo),
            "{step}: an unrelated file changed the hash"
        );
        repo.write("shared/s.sh", "echo changed\n");
        repo.commit("shared");
        assert_ne!(
            before,
            hash_in(&repo),
            "{step}: the shared script it runs must count"
        );
    }
    for step in [
        // A quote between the action path and the rest hides where the word ends.
        "    - run: sh \"$GITHUB_ACTION_PATH\"/../../../shared/s.sh\n      shell: sh\n",
        "    - run: sh ../../../shared/s.sh\n      shell: sh\n      working-directory: ${{ github.action_path }}\n",
        // Out of the project.
        "    - run: sh $GITHUB_ACTION_PATH/../../../../outside.sh\n      shell: sh\n",
        // A `cd` to it is never placed.
        "    - run: cd \"$GITHUB_ACTION_PATH\" && sh ../../../shared/s.sh\n      shell: sh\n",
    ] {
        unhashable(&action_repo(step, ""), step);
    }
}

/// The second review's probes: every way a step computes a path from the action path, or names
/// it in a spelling cigen doesn't place, is unhashable. Each was a false skip before.
#[test]
fn a_path_computed_from_the_action_path_is_unhashable() {
    for (step, calling) in [
        (
            "run: sh ${{ github['action_path'] }}/../../../shared/s.sh",
            "",
        ),
        ("run: sh ${{ github['action_path'] }}/run.sh", ""),
        (
            r#"run: sh "$(dirname "$(dirname "$(dirname "$GITHUB_ACTION_PATH")")")/shared/s.sh""#,
            "",
        ),
        (r#"run: sh "${GITHUB_ACTION_PATH%/*/*/*}/shared/s.sh""#, ""),
        (
            r#"run: D=.; sh "$GITHUB_ACTION_PATH/$D$D/$D$D/$D$D/shared/s.sh""#,
            "",
        ),
        (
            r#"run: sh "$GITHUB_ACTION_PATH/$UP/$UP/$UP/shared/s.sh""#,
            "            env:\n              UP: ..\n",
        ),
        (
            r#"run: sh "${{ github.action_path }}/${{ inputs.rel }}/s.sh""#,
            "            with:\n              rel: ../../../shared\n",
        ),
    ] {
        let step = format!("    - {step}\n      shell: sh\n");
        unhashable(&action_repo(&step, calling), &step);
    }
}

/// A literal path after the action path is hashed, as the action's own file.
#[test]
fn a_literal_path_from_the_action_path_is_hashed() {
    let hash = |script: &str| {
        let repo = action_repo(
            "    - run: sh \"${{ github.action_path }}/run.sh\"\n      shell: sh\n",
            "",
        );
        repo.write(".github/actions/check/run.sh", script);
        repo.commit("script");
        hash_in(&repo)
    };
    assert_eq!(hash("echo one\n"), hash("echo one\n"));
    assert_ne!(hash("echo one\n"), hash("echo two\n"));
}

/// The third review's probes: the action path handed on bare (to a command, a later step through
/// `$GITHUB_ENV`, or an output), or the action's own folder as the working directory.
#[test]
fn any_use_but_a_literal_file_is_unhashable() {
    for steps in [
        "    - run: P=$(echo \"$GITHUB_ACTION_PATH\" | sed 's|/[^/]*/[^/]*/[^/]*$||'); sh \"$P/shared/s.sh\"\n      shell: sh\n",
        "    - run: echo \"AP=$GITHUB_ACTION_PATH\" >> \"$GITHUB_ENV\"\n      shell: sh\n    - run: sh \"$AP/../../../shared/s.sh\"\n      shell: sh\n",
        "    - id: p\n      run: echo \"d=$GITHUB_ACTION_PATH\" >> \"$GITHUB_OUTPUT\"\n      shell: sh\n    - run: sh \"${{ steps.p.outputs.d }}/../../../shared/s.sh\"\n      shell: sh\n",
        "    - run: npm ci\n      shell: sh\n      working-directory: ${{ github.action_path }}\n",
    ] {
        unhashable(&action_repo(steps, ""), steps);
    }
}

/// The fourth review's probes: a literal path that names a directory, and a path from there
/// (`..` from a variable, or spelled in octal), and the action's own files computing a path.
#[test]
fn a_directory_or_a_file_computing_a_path_is_unhashable() {
    let with = |steps: &str, calling: &str, files: &[(&str, &str)]| {
        let repo = action_repo(steps, calling);
        repo.write(".github/actions/check/sub/x", "x\n");
        for (path, text) in files {
            repo.write(&format!(".github/actions/check/{path}"), text);
        }
        repo.commit("files");
        repo
    };
    let up = "            env:\n              UP: ../../../..\n";
    for (steps, calling, files) in [
        (
            "    - run: |\n        cd \"$GITHUB_ACTION_PATH/sub\"\n        cd \"$UP/shared\"\n        sh s.sh\n      shell: sh\n",
            up,
            &[][..],
        ),
        (
            "    - run: cd \"$UP/shared\" && sh s.sh\n      shell: sh\n      working-directory: ${{ github.action_path }}/sub\n",
            up,
            &[],
        ),
        (
            "    - run: |\n        cd \"$GITHUB_ACTION_PATH/sub\"\n        cd \"$(printf '\\056\\056/\\056\\056/\\056\\056/\\056\\056/shared')\"\n        sh s.sh\n      shell: sh\n",
            "",
            &[],
        ),
        (
            "    - run: sh \"$GITHUB_ACTION_PATH/run.sh\"\n      shell: sh\n",
            "",
            &[("run.sh", ". \"$GITHUB_ACTION_PATH/../../../shared/s.sh\"\n")],
        ),
    ] {
        unhashable(&with(steps, calling, files), steps);
    }
    let node = with(
        "",
        "",
        &[
            ("action.yml", "runs:\n  using: node20\n  main: index.js\n"),
            (
                "index.js",
                "require('child_process').execSync('sh ' + require('path').join(__dirname, 'x'))\n",
            ),
        ],
    );
    unhashable(&node, "a JavaScript action using __dirname");
}

/// The action's files are read wherever they are: in a Docker action with no `action.yml`, and
/// through a link to a directory elsewhere in the repository.
#[cfg(unix)]
#[test]
fn every_file_of_the_action_is_read() {
    let docker = FixtureRepo::new();
    docker
        .write("cigen.yml", &format!("{CONFIG}{USES}"))
        .write("src/lib.rs", "pub fn one() {}\n")
        .write(
            ".github/actions/check/Dockerfile",
            "FROM alpine\nCOPY run.sh /run.sh\n",
        )
        .write(
            ".github/actions/check/run.sh",
            ". \"$(dirname \"$0\")/x.sh\"\n",
        );
    docker.commit("initial");
    unhashable(&docker, "a Docker action's script using $0");

    let linked = action_repo(
        "    - run: sh \"$GITHUB_ACTION_PATH/run.sh\"\n      shell: sh\n",
        "",
    );
    linked
        .write(".github/actions/check/run.sh", "echo run\n")
        .write("shared/lib/s.sh", ". ../s.sh\n");
    std::os::unix::fs::symlink(
        "../../../shared/lib",
        linked.path().join(".github/actions/check/lib"),
    )
    .unwrap();
    linked.commit("link");
    unhashable(
        &linked,
        "a file computing a path through a linked directory",
    );
}
