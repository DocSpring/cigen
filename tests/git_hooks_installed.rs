//! #533: a command that may install git hooks (`pre-commit install`, `npx husky`, any package
//! manager command, whose scripts may run husky) writes `.git/hooks/*` or sets `core.hooksPath`,
//! and nearly every git command runs some hook without naming it. After one, in the step or a
//! later one, any git command makes the job unhashable: a new hash on every run of a commit.
//! Without the installer, editing the hook leaves a stable hash and the job skips as before.

mod support;

use support::fixture_repo::FixtureRepo;

const ACTION: &str = ".github/actions/setup/action.yml";

/// Two runs of `cigen hash --job test` over a job with `extra` config and `steps` (YAML list
/// items), in a repo with a husky hook, a `prepare` script and `files`.
fn hashes(extra: &str, steps: &str, files: &[(&str, &str)]) -> (String, String) {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
             inputs: ['src/**']\n{extra}        steps:\n{steps}"
        ),
    )
    .write(".husky/pre-commit", "echo hook\n")
    .write("package.json", "{\"scripts\": {\"prepare\": \"husky\"}}\n")
    .write("src/lib.rs", "pub fn one() {}\n");
    for (path, text) in files {
        repo.write(path, text);
    }
    repo.commit("a job");
    let hash = || {
        let output = (support::cigen().current_dir(repo.path()))
            .args(["hash", "--job", "test"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    (hash(), hash())
}

/// YAML steps, one `run:` for each of `commands`.
fn runs(commands: &[&str]) -> String {
    (commands.iter())
        .map(|command| format!("          - run: {command}\n"))
        .collect()
}

fn unhashable(extra: &str, steps: &str, files: &[(&str, &str)]) -> bool {
    let (one, two) = hashes(extra, steps, files);
    one != two
}

#[test]
fn an_installer_then_a_git_command_makes_the_job_unhashable() {
    for install in [
        "pre-commit install",
        "env npx husky",
        "sudo npx husky",
        "env CI=1 npm ci",
        "nice npm ci",
        "timeout 300 npm ci",
        "npm run prepare",
        "npm test",
        "yarn prepare",
        "pnpm husky",
        "npm rebuild",
        "npm it",
        "npm --prefix . ci",
        "corepack pnpm install",
        "npm ci --ignore-scripts && npm run prepare",
        "uvx pre-commit install",
        "poetry run pre-commit install",
        "python -m pre_commit install",
        "npx lefthook install",
        "flock /tmp/l npm ci",
        "taskset -c 0 npx husky",
    ] {
        for git in [
            "git commit -m release",
            "env git add .",
            "/usr/bin/git fetch",
            "gh pr checkout 1",
            "hub commit -m release",
            "flock /tmp/l git commit -m release",
            "taskset -c 0 git commit -m release",
            "npm version patch",
            "yarn version --patch",
            "npm --loglevel silent version patch",
            "npm --prefix . version patch",
            "yarn --cwd . version --patch",
            "npm verison patch",
            "npm vers patch",
            "npm veri patch",
            "corepack npm version patch",
            "corepack yarn@1.22.22 version --patch",
            "npx -y npm@latest version patch",
            "npm version patch --no-commit-hooks",
            "npm version patch --no-git-tag-version --git-tag-version",
        ] {
            assert!(
                unhashable("", &runs(&[install, git]), &[]),
                "{install}, then {git}"
            );
            let one = format!("{install} && {git}");
            assert!(unhashable("", &runs(&[&one]), &[]), "{one}");
        }
    }
}

/// #574: a package manager command that runs a script the project names, or only looks a package
/// up, isn't npm's `version`, whatever words follow: after an installer it leaves the hash stable.
/// Where cigen can't tell which word is the command, any `vers` or `veri` word still counts.
#[test]
fn a_script_or_a_lookup_after_an_installer_keeps_a_stable_hash() {
    for command in [
        "npm run verify",
        "npm run-script verify",
        "npm rum verify",
        "npm urn version",
        "npm --prefix . run verify",
        "npm -s run verify -- --version",
        "npm --loglevel=silent run verify",
        "pnpm run verify",
        "bun run verify",
        "yarn verify",
        "yarn run verify",
        "yarn versions",
        "npm v react version",
        "npm view react version",
        "npm info react versions",
        "npm show react version",
        "corepack yarn verify",
    ] {
        assert!(
            !unhashable("", &runs(&["npm ci", command]), &[]),
            "npm ci, then {command}"
        );
    }
    for command in [
        "npm version patch",
        "npm --prefix . version",
        "corepack yarn version",
        "yarn run version",
        "yarn workspace app version --patch",
        "npm --loglevel silent run version",
        "npm --unknown run verify",
        // `run` is the value of `--loglevel` there, and `version` the command.
        "npm --loglevel run version",
        "pnpm version patch",
        "bun pm version patch",
    ] {
        assert!(
            unhashable("", &runs(&["npm ci", command]), &[]),
            "npm ci, then {command}"
        );
    }
}

#[test]
fn installs_outside_run_steps_count() {
    let commit = runs(&["git commit -m release"]);
    // The node module's `npm ci`.
    let lockfile = [
        (".nvmrc", "22\n"),
        (
            "package-lock.json",
            "{\"lockfileVersion\":3,\"packages\":{}}\n",
        ),
    ];
    assert!(unhashable("        modules: [node]\n", &commit, &lockfile));
    // A local composite action that installs, and pnpm/action-setup's `run_install`.
    let composite = "runs:\n  using: composite\n  steps:\n    - run: CI=1 timeout 300 npm ci\n      shell: bash\n";
    let action = format!("          - uses: ./.github/actions/setup\n{commit}");
    assert!(unhashable("", &action, &[(ACTION, composite)]));
    let pnpm = format!(
        "          - uses: pnpm/action-setup@a7487c7e89a18df4991f7f222e4898a00d66ddda\n            \
         with:\n              run_install: true\n{commit}"
    );
    assert!(unhashable("", &pnpm, &[]));
    // The action and its input in any case, as GitHub matches them (#668).
    let capitalised = format!(
        "          - uses: Pnpm/Action-Setup@a7487c7e89a18df4991f7f222e4898a00d66ddda\n            \
         with:\n              Run_Install: true\n{commit}"
    );
    assert!(unhashable("", &capitalised, &[]));
    // An action whose steps commit after an install.
    let commits =
        "runs:\n  using: composite\n  steps:\n    - run: git commit -m x\n      shell: bash\n";
    let after = format!(
        "{}          - uses: ./.github/actions/setup\n",
        runs(&["npm ci"])
    );
    assert!(unhashable("", &after, &[(ACTION, commits)]));
}

#[test]
fn without_an_installer_the_job_keeps_a_stable_hash() {
    for steps in [
        ["npm ci --ignore-scripts", "git commit -m release"],
        ["npm view husky version", "git commit -m release"],
        ["npm ci", "npm test"],
        ["npm --prefix . view husky version", "git commit -m release"],
        ["pre-commit install-hooks", "git log -1"],
        ["cargo test", "git commit -m release"],
        ["npm ci", "cargo test"],
    ] {
        assert!(!unhashable("", &runs(&steps), &[]), "{steps:?}");
    }
    let quiet = "          - uses: pnpm/action-setup@a7487c7e89a18df4991f7f222e4898a00d66ddda\n            \
                 with:\n              run_install: false\n";
    assert!(!unhashable(
        "",
        &format!("{quiet}{}", runs(&["git commit -m x"])),
        &[]
    ));
}
