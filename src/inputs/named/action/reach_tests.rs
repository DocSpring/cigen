//! The action path placed in the action's directory, inside a project laid out as a repository:
//! the action in `.github/actions/x`, another in `.github/actions/y`, a shared script in
//! `.github/actions/shared`.

use super::super::escapes;
use std::fs;
use std::path::Path;

fn project() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    for (file, text) in [
        (".github/actions/x/run.sh", "echo run\n"),
        (".github/actions/x/script.sh", "yarn test $DB_OPTIONS\n"),
        (".github/actions/x/py", "#!/usr/bin/env python3\nprint(1)\n"),
        (".github/actions/x/sub/s.sh", "echo s\n"),
        (".github/actions/y/run.sh", "echo y\n"),
        (".github/actions/shared/s.sh", "echo shared\n"),
    ] {
        let path = root.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    root
}

/// The files outside the action `escapes` returns for a composite action of `steps` (YAML under
/// `steps:`), relative to the project; Err when the action path escapes.
fn reached(root: &Path, steps: &str) -> Result<Vec<String>, &'static str> {
    let yaml = format!("runs:\n  using: composite\n  steps:\n{steps}");
    let metadata =
        serde_json::to_value(serde_yaml::from_str::<serde_yaml::Value>(&yaml).unwrap()).unwrap();
    escapes(&metadata, &root.join(".github/actions/x"), root)
}

fn step(run: &str) -> String {
    format!("    - shell: bash\n      run: {run}\n")
}

#[test]
fn the_action_path_is_the_actions_own_directory() {
    let root = project();
    let root = root.path();
    // strapi's form: the script as the command, no `#!` line, inputs passed through `env:`.
    let strapi = "    - run: $GITHUB_ACTION_PATH/script.sh\n      shell: bash\n      env:\n        DB_OPTIONS: ${{ inputs.dbOptions }}\n";
    assert_eq!(reached(root, strapi), Ok(vec![]));
    assert_eq!(
        reached(root, &step("sh ${{ github.action_path }}/run.sh")),
        Ok(vec![])
    );
    assert_eq!(
        reached(root, &step("sh \"$GITHUB_ACTION_PATH/../shared/s.sh\"")),
        Ok(vec![".github/actions/shared/s.sh".to_string()])
    );
}

#[test]
fn a_path_that_leaves_the_project_or_a_cd_escapes() {
    let root = project();
    let root = root.path();
    for run in [
        "sh $GITHUB_ACTION_PATH/../../../../outside.sh",
        "cd $GITHUB_ACTION_PATH && sh ../../../../outside.sh",
        "cd $GITHUB_ACTION_PATH && cd .. && sh x.sh",
        "cd $GITHUB_ACTION_PATH && pushd sub",
        "cd $GITHUB_ACTION_PATH/sub && sh s.sh",
        "cd $GITHUB_ACTION_PATH x",
        "cd -P $GITHUB_ACTION_PATH && sh run.sh",
        "sh $GITHUB_ACTION_PATH/../shared",
        "sh $GITHUB_ACTION_PATH/../shared/missing.sh",
        "$GITHUB_ACTION_PATH/py",
        "cd $GITHUB_ACTION_PATH && sh \"$(dirname run.sh)/s.sh\"",
        "sh $GITHUB_ACTION_PATH/run.sh ${{ inputs.args }}",
        // A `cd` to the action path is never placed (round 2 of the review of #419: a script
        // run there can build a path at run time).
        "cd \"$GITHUB_ACTION_PATH\" && sh run.sh",
        "cd $GITHUB_ACTION_PATH; sh ../shared/s.sh",
        "|\n        cd ${GITHUB_ACTION_PATH}\n        sh sub/s.sh",
        "cd $GITHUB_ACTION_PATH && make -C../shared",
        "cd $GITHUB_ACTION_PATH && sh \"$S\"",
        "cd $GITHUB_ACTION_PATH && ${{ env.CMD }}",
        "cd $GITHUB_ACTION_PATH && make -C ../shared",
        "cd $GITHUB_ACTION_PATH && python3 ../shared/s.sh",
        "cd $GITHUB_ACTION_PATH && sh ../sub/missing.sh",
        "cd $GITHUB_ACTION_PATH && pwd",
        "cd $GITHUB_ACTION_PATH && echo \u{a0}../shared/s.sh",
        "cd $GITHUB_ACTION_PATH && sh `echo run.sh`",
        "echo; cd $GITHUB_ACTION_PATH && sh ../shared/s.sh",
        "D=$(cd \"$GITHUB_ACTION_PATH\" && pwd)",
        "if false; then cd $GITHUB_ACTION_PATH; fi; sh run.sh",
        "sh $GITHUB_ACTION_PATH/run.sh; sh \"${D/x/shared}/s.sh\"",
        "sh $GITHUB_ACTION_PATH/run.sh; sh \"${D:0:5}/s.sh\"",
        "sh $GITHUB_ACTION_PATH/run.sh; ${{ env.CMD }}",
    ] {
        assert!(reached(root, &step(run)).is_err(), "{run}");
    }
    // Outside a step's `run:`, a path out of the action isn't run, so it stays a mention.
    let env = "    - run: echo\n      shell: bash\n      env:\n        P: ${{ github.action_path }}/../shared/s.sh\n";
    assert!(reached(root, env).is_err());
    // An input that sets a variable changing what runs or where it looks (round 2 of #419).
    for name in ["PATH", "BASH_ENV", "CDPATH", "LD_PRELOAD", "GITHUB_ENV"] {
        let steps = format!(
            "    - run: sh $GITHUB_ACTION_PATH/run.sh\n      shell: bash\n      env:\n        {name}: ${{{{ inputs.x }}}}\n"
        );
        assert!(reached(root, &steps).is_err(), "{name}");
    }
    // A default (`${X:-a}`) computes no path.
    assert_eq!(
        reached(root, &step("sh $GITHUB_ACTION_PATH/run.sh \"${X:-a}\"")),
        Ok(vec![])
    );
}
