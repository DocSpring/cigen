//! A variable that points a tool at a config file in the project (`PIP_CONFIG_FILE`,
//! `TS_NODE_PROJECT`, `BABEL_CONFIG_FILE`) never lets a job skip when that file changes: cigen
//! refuses the step, or the file moves the job's hash. Checked when #592 added the load paths:
//! a value cigen reads as a project file makes that file an input (`PIP_CONFIG_FILE=ci/pip.conf`,
//! a name of the user's own too), and one it can't follow (`export X="$PWD/…"`, a listed name
//! such as `BUNDLE_GEMFILE`, a `.js` file) makes the job hash every file. Either way the job
//! runs when the file changes.

mod support;

use support::fixture_repo::FixtureRepo;

/// A job whose one step runs `run`, with only `src/**` as inputs, and `ci/` outside them.
fn repo(run: &str, file: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!(
                "image: ubuntu-latest\ninputs: \"src/**\"\nsteps:\n  - name: Run tests\n    \
                 run: {run}\n"
            ),
        )
        .write("src/index.ts", "export const one = 1;\n")
        .write(file, "first\n");
    repo.commit("a job");
    repo
}

fn hash(repo: &FixtureRepo) -> Option<String> {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    output
        .status
        .success()
        .then(|| String::from_utf8(output.stdout).unwrap())
}

#[test]
fn a_config_file_a_variable_names_never_skips() {
    for (name, file) in [
        ("PIP_CONFIG_FILE", "ci/pip.conf"),
        ("NPM_CONFIG_USERCONFIG", "ci/npmrc"),
        ("npm_config_userconfig", "ci/npmrc"),
        ("TS_NODE_PROJECT", "tsconfig.ci.json"),
        ("BUNDLE_GEMFILE", "ci/Gemfile"),
        ("BABEL_CONFIG_FILE", "ci/babel.config.json"),
        ("ESLINT_USE_FLAT_CONFIG", "ci/eslint.config.js"),
        ("TOOL_CONFIG", "ci/tool.yml"),
    ] {
        for run in [
            format!("{name}={file} make"),
            format!("|\n      export {name}=\"$PWD/{file}\"\n      make"),
            format!("|\n      echo \"{name}=$GITHUB_WORKSPACE/{file}\" >> \"$GITHUB_ENV\""),
        ] {
            let repo = repo(&run, file);
            let Some(before) = hash(&repo) else {
                continue;
            };
            repo.write(file, "second\n");
            repo.commit("change the config");
            assert_ne!(Some(before), hash(&repo), "{run}");
        }
    }
}
