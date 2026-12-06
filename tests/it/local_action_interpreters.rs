//! The eleventh review of #169: a file of a local action is read in the language of what runs
//! it, not the one its name or first line suggests. Each case reads a file outside the action
//! (`.github/actions/shared/cfg.json`, or a module in `.github/actions/node_modules`) as it would
//! at run time; editing that file must not leave the job skipping on an old hash, so each job
//! is unhashable.

use crate::support;

use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        inputs: [\"src/**\"]\n        steps:\n          - uses: ./.github/actions/check\n";

const ACTION: &str = ".github/actions/check";

/// The file outside the action each case reads.
const TARGET: &str = ".github/actions/shared/cfg.json";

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

/// An action with `metadata` as its action.yml and `files` beside it.
fn repo(metadata: &str, files: &[(&str, &str)]) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", CONFIG)
        .write("src/lib.rs", "pub fn one() {}\n")
        .write(TARGET, "{\"a\":1}\n")
        .write(
            ".github/actions/node_modules/cfgmod/index.js",
            "module.exports = 1;\n",
        )
        .write(&format!("{ACTION}/action.yml"), metadata);
    for (path, contents) in files {
        repo.write(&format!("{ACTION}/{path}"), contents);
    }
    repo.commit("initial");
    repo
}

fn composite(run: &str) -> String {
    format!("runs:\n  using: composite\n  steps:\n    - run: {run}\n      shell: bash\n")
}

/// The job is unhashable, and so an edit to `read` (which the action reads at run time) can't
/// be skipped over.
fn never_skips_over(repo: &FixtureRepo, read: &str, what: &str) {
    let first = hash_in(repo);
    assert_ne!(first, hash_in(repo), "{what}: the job must be unhashable");
    repo.write(read, "{\"a\":2}\n");
    repo.commit("edit what the action reads");
    assert_ne!(first, hash_in(repo), "{what}");
}

#[test]
fn another_language_in_a_shell_named_file_is_unhashable() {
    let python = "from pathlib import Path\nprint((Path(__file__).resolve().parent.parent / 'shared' / 'cfg.json').read_text())\n";
    let node = "const p = require('path');\nconst d = p.parse(p.parse(process.argv[1]).dir).dir;\nconsole.log(require('fs').readFileSync(p.join(d, 'shared', 'cfg.json'), 'utf8'));\n";
    let shebang_python = "#!/bin/sh\nimport os, sys\nroot = os.path.split(os.path.split(os.path.abspath(sys.argv[0]))[0])[0]\nprint(open(os.path.join(root, 'shared', 'cfg.json')).read())\n";
    let ruby =
        "require 'pathname'\nputs Pathname.new(__dir__).parent.join('shared/cfg.json').read\n";
    for (run, file, body) in [
        ("python3 $GITHUB_ACTION_PATH/main.sh", "main.sh", python),
        ("node $GITHUB_ACTION_PATH/main.sh", "main.sh", node),
        ("python3 $GITHUB_ACTION_PATH/tool", "tool", shebang_python),
        ("ruby $GITHUB_ACTION_PATH/m.sh", "m.sh", ruby),
    ] {
        never_skips_over(&repo(&composite(run), &[(file, body)]), TARGET, run);
    }
}

#[test]
fn a_javascript_action_is_unhashable_whatever_its_files_are_named() {
    let own_place = "const p = require('path');\nconst d = p.parse(p.parse(module.filename).dir).dir;\nconsole.log(require('fs').readFileSync(p.join(d, 'shared', 'cfg.json'), 'utf8'));\n";
    let node = |main: &str| format!("runs:\n  using: node20\n  main: {main}\n");
    never_skips_over(
        &repo(&node("index.sh"), &[("index.sh", own_place)]),
        TARGET,
        "main: index.sh",
    );
    // Node skips a `#!` line, so a `sh` shebang doesn't make it shell.
    never_skips_over(
        &repo(
            &node("main"),
            &[("main", &format!("#!/bin/sh\n{own_place}"))],
        ),
        TARGET,
        "main: main with a sh shebang",
    );
    // A bare require resolves through `node_modules` above the action.
    never_skips_over(
        &repo(
            &node("index.sh"),
            &[("index.sh", "console.log(require('cfgmod'))\n")],
        ),
        ".github/actions/node_modules/cfgmod/index.js",
        "a bare require",
    );
}

/// A Docker entrypoint picks the language the image reads a file in.
#[test]
fn a_docker_entrypoint_other_than_a_shell_is_unhashable() {
    let metadata = "runs:\n  using: docker\n  image: Dockerfile\n  entrypoint: python3\n  args: [\"/x/m.sh\"]\n";
    never_skips_over(
        &repo(
            metadata,
            &[
                ("Dockerfile", "FROM python:3\nCOPY . /x\n"),
                (
                    "m.sh",
                    "print(open('/github/workspace/.github/actions/shared/cfg.json').read())\n",
                ),
            ],
        ),
        TARGET,
        "entrypoint: python3",
    );
}

/// Bash finds its own file through `caller`, `/proc`, `declare -F` and `ps`, and a `sed` then
/// takes its parent with no `..` or `dirname`.
#[test]
fn a_shell_script_that_finds_its_own_place_another_way_is_unhashable() {
    let parent = "up=$(echo \"$me\" | sed \"s,/[^/]*/[^/]*\\$,,\")\ncat \"$up/shared/cfg.json\"\n";
    for find in [
        "f() { set -- $(caller 0); echo \"$3\"; }\nme=$(f)\n",
        "me=$(tr \"\\0\" \"\\n\" < /proc/$$/cmdline | tail -n 1)\n",
        "shopt -s extdebug; f() { :; }\nset -- $(declare -F f)\nme=$3\n",
        "me=$(ps -o args= -p $$ | awk \"{print \\$2}\")\n",
        // `--debugger` turns `extdebug` on without naming it.
        "#!/bin/bash --debugger\nf() { :; }\nset -- $(declare -F f)\nme=$3\n",
    ] {
        let script = format!("{find}{parent}");
        never_skips_over(
            &repo(
                &composite("bash $GITHUB_ACTION_PATH/run.sh"),
                &[("run.sh", &script)],
            ),
            TARGET,
            find,
        );
    }
}

/// The same action run by `bash` still hashes, and an edit to its script reruns the job.
#[test]
fn a_script_a_shell_runs_still_hashes() {
    let repo = repo(
        &composite("bash $GITHUB_ACTION_PATH/run.sh && $GITHUB_ACTION_PATH/tool"),
        &[("run.sh", "echo hi\n"), ("tool", "#!/bin/sh\necho tool\n")],
    );
    let first = hash_in(&repo);
    assert_eq!(first, hash_in(&repo));
    repo.write(&format!("{ACTION}/run.sh"), "echo changed\n");
    repo.commit("edit");
    assert_ne!(first, hash_in(&repo));
}
