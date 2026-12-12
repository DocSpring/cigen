//! #635's third and fourth reviews, end to end: every write into the project notes the folders it fills and
//! their parents; a short option's attached value, an expression in any form and a local
//! action's `with:` reach them; and the runner's literal paths name the roots. Each makes the job
//! always run, which a changed download then reruns.

mod support;

use support::fixture_repo::FixtureRepo;

/// The job always runs, whatever refuses it.
const RUNS: &str = "this hash is used once";

/// `cigen explain test` for a job whose first step runs `first` and whose second is `second`, a
/// step's YAML (`run: …` or `uses: ./.github/actions/check`, which runs `action`).
fn explained_on(image: &str, first: &str, second: &str, action: &str) -> String {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: {image}\n        \
             inputs: ['src/**']\n        steps:\n          - run: '{first}'\n          - {second}\n"
        ),
    )
    .write("src/lib.rs", "pub fn one() {}\n")
    // `npx eslint` runs the copy the project declares (#715).
    .write("package.json", "{\"devDependencies\": {\"eslint\": \"^9.0.0\"}}\n")
    .write("tools/check.sh", "for f in \"$1\"/*.sh; do sh \"$f\"; done\n")
    .write(
        ".github/actions/check/action.yml",
        &format!(
            "name: check\ninputs:\n  dir:\n    required: false\nruns:\n  using: composite\n  steps:\n    \
             - run: {action}\n      shell: bash\n"
        ),
    );
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["explain", "test"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn explained(first: &str, second: &str) -> String {
    explained_on("rust:latest", first, &format!("run: '{second}'"), "true")
}

#[test]
fn a_project_folder_any_write_filled_always_runs() {
    for first in [
        "scp host:/x.sh dl/x.sh",
        "rsync host:/x.sh dl/x.sh",
        "install -D /tmp/x.sh dl/x.sh",
        "mv /tmp/x.sh dl/x.sh",
        "dd if=/tmp/x.sh of=dl/x.sh",
        "cat /tmp/x.sh > dl/x.sh",
        "cp /tmp/x.sh dl/",
        "cp /tmp/x.sh dl",
        "cp -t dl /tmp/x.sh",
    ] {
        let explained = explained(first, "tools/check.sh dl");
        assert!(explained.contains(RUNS), "{first}: {explained}");
    }
    // A copy's source folder isn't one it fills, and a folder nothing wrote reads.
    for (first, second) in [
        ("cp /tmp/x.sh dl/x.sh", "tools/check.sh src"),
        ("cp src/a.sh dl/", "tools/check.sh src"),
        // rsync's `-t` copies times; it names no folder.
        ("rsync -t src/a.sh dl/a.sh", "tools/check.sh src"),
    ] {
        let explained = explained(first, second);
        assert!(
            !explained.contains(RUNS),
            "{first} then {second}: {explained}"
        );
    }
}

#[test]
fn a_parent_of_a_project_folder_a_write_filled_always_runs() {
    let first = "curl -fsSL -o tools/dl/x.sh https://example.com/x.sh";
    for second in [
        "tools/check.sh tools",
        "tools/check.sh ./tools/",
        "tools/check.sh tools/dl",
    ] {
        let explained = explained(first, second);
        assert!(explained.contains(RUNS), "{second}: {explained}");
    }
    assert!(!explained(first, "tools/check.sh src").contains(RUNS));
}

#[test]
fn a_short_option_naming_a_project_folder_attached_always_runs() {
    let first = "curl -fsSL -o dl/Helper.pm https://example.com/Helper.pm";
    for second in [
        "perl -Idl tools/t.pl",
        "gcc -Idl src/a.c",
        "tools/check.sh -Ddl",
    ] {
        let explained = explained(first, second);
        assert!(explained.contains(RUNS), "{second}: {explained}");
    }
    assert!(!explained(first, "tools/check.sh -Dsrc").contains(RUNS));
}

#[test]
fn an_expression_mentioning_a_root_in_a_local_action_always_runs() {
    let first = "curl -fsSL -o \"$RUNNER_TEMP/dl/x.sh\" https://example.com/x.sh";
    for action in [
        "tools/check.sh ${{ format('{0}/dl', runner.temp) }}",
        "tools/check.sh ${{ runner['temp'] }}/dl",
        "tools/check.sh ${{ runner.temp || '/x' }}/dl",
        "tools/check.sh ${{ env['RUNNER_TEMP'] }}/dl",
    ] {
        let explained = explained_on(
            "rust:latest",
            first,
            "uses: ./.github/actions/check",
            action,
        );
        assert!(explained.contains(RUNS), "{action}: {explained}");
    }
}

#[test]
fn a_local_action_given_a_written_folder_or_file_with_with_always_runs() {
    let uses = |value: &str| {
        format!("uses: ./.github/actions/check\n            with:\n              dir: {value}")
    };
    for (first, value, action) in [
        (
            "curl -fsSL -o \"$RUNNER_TEMP/dl/x.sh\" https://example.com/x.sh",
            "${{ runner.temp }}/dl",
            "tools/check.sh \"${{ inputs.dir }}\"",
        ),
        (
            "curl -fsSL -o /tmp/dl/x.sh https://example.com/x.sh",
            "/tmp/dl",
            "tools/check.sh \"${{ inputs.dir }}\"",
        ),
        (
            "curl -fsSL -o /tmp/dl/x.sh https://example.com/x.sh",
            "/tmp/dl/x.sh",
            "sh \"${{ inputs.dir }}\"",
        ),
    ] {
        let explained = explained_on("rust:latest", first, &uses(value), action);
        assert!(explained.contains(RUNS), "{value}: {explained}");
    }
    let first = "curl -fsSL -o /tmp/dl/x.sh https://example.com/x.sh";
    let action = "tools/check.sh \"${{ inputs.dir }}\"";
    let explained = explained_on("rust:latest", first, &uses("src"), action);
    assert!(!explained.contains(RUNS), "{explained}");
}

#[test]
fn the_runners_literal_paths_name_the_roots() {
    let temp = "curl -fsSL -o \"$RUNNER_TEMP/dl/x.sh\" https://example.com/x.sh";
    for (image, second) in [
        ("rust:latest", "tools/check.sh /home/runner/work/_temp/dl"),
        ("macos-latest", "tools/check.sh /Users/runner/work/_temp/dl"),
    ] {
        let explained = explained_on(image, temp, &format!("run: '{second}'"), "true");
        assert!(explained.contains(RUNS), "{second}: {explained}");
    }
    assert!(!explained(temp, "tools/check.sh /home/runner/work/_temp/other").contains(RUNS));
    let project = "curl -fsSL -o dl/x.sh https://example.com/x.sh";
    let explained = explained(project, "tools/check.sh /home/runner/work/r/r/dl");
    assert!(explained.contains(RUNS), "{explained}");
}

#[test]
fn the_root_spelled_any_way_after_a_download_always_runs() {
    let first = "curl -fsSL -o dl/x.sh https://example.com/x.sh";
    for second in [
        "tools/check.sh ./.",
        "tools/check.sh .//",
        "tools/check.sh ././",
    ] {
        let explained = explained(first, second);
        assert!(explained.contains(RUNS), "{second}: {explained}");
    }
}

/// A write whose content the hash covers (a copy of a project file, a redirect of a command's
/// output) notes its folder but not the root or its parents, so a tool given `.` still skips.
#[test]
fn a_write_the_hash_covers_leaves_tools_given_the_root_skipping() {
    for first in [
        "cp .env.example .env",
        "echo ok > out.txt",
        "cargo test > test.log",
        "cp src/a.sh tools/dl/a.sh",
        "git status --short > status.txt",
        "git rev-parse HEAD > sha.txt",
        "git show HEAD:src/a.sh > tools/dl/a.sh",
        "git log --grep=upstream > log.txt",
        "echo \"$GITHUB_WORKSPACE\" > where.txt",
        "echo ok | sort > out.txt",
    ] {
        for second in [
            "npx eslint .",
            "ruff check .",
            "docker build .",
            "prettier --check .",
            "black --check .",
            "pip install -e .",
        ] {
            let explained = explained(first, second);
            assert!(
                !explained.contains(RUNS),
                "{first} then {second}: {explained}"
            );
        }
    }
    // Its folder still counts.
    assert!(explained("cp src/a.sh dl/a.sh", "tools/check.sh dl").contains(RUNS));
    // The parents and the root count after a write cigen can't see: a download, a remote copy,
    // a copy from outside the project.
    for first in [
        "curl -fsSL -o tools/dl/x.sh https://example.com/x.sh",
        "scp host:/x.sh tools/dl/x.sh",
        "cp /tmp/x.sh tools/dl/x.sh",
        "cat /tmp/x.sh > tools/dl/x.sh",
        // #635's fifth review: a redirect of what the network, another git ref or a value
        // cigen doesn't see printed, or of a pipe from one.
        "gh api repos/o/r/contents/x.sh > tools/dl/x.sh",
        "git show origin/main:x.sh > tools/dl/x.sh",
        "git log origin/main..HEAD > tools/dl/x.sh",
        "git show HEAD~1:tools/x.sh > tools/dl/x.sh",
        "git show main:tools/x.sh > tools/dl/x.sh",
        "printf \"%s\" \"$SCRIPT\" > tools/dl/x.sh",
        "echo \"$SCRIPT\" > tools/dl/x.sh",
        "docker run --rm img cat /x.sh > tools/dl/x.sh",
        "gh api repos/o/r/contents/x.sh | jq -r .content > tools/dl/x.sh",
    ] {
        for second in ["npx eslint .", "tools/check.sh tools"] {
            let explained = explained(first, second);
            assert!(
                explained.contains(RUNS),
                "{first} then {second}: {explained}"
            );
        }
    }
}
