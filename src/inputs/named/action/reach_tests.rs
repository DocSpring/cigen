//! The action path placed in the action's directory, inside a project laid out as a repository:
//! the action in `.github/actions/x`, another in `.github/actions/y`, a shared script in
//! `.github/actions/shared`.

use super::super::escapes;
use std::fs;
use std::path::{Path, PathBuf};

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
    let real = fs::canonicalize(root).unwrap();
    let files = escapes(&metadata, &root.join(".github/actions/x"), root)?;
    Ok(files
        .iter()
        .map(|file: &PathBuf| {
            file.strip_prefix(&real)
                .unwrap()
                .to_string_lossy()
                .into_owned()
        })
        .collect())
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
    assert_eq!(
        reached(root, &step("cd \"$GITHUB_ACTION_PATH\" && sh run.sh")),
        Ok(vec![])
    );
    assert_eq!(
        reached(root, &step("cd $GITHUB_ACTION_PATH; sh ../shared/s.sh")),
        Ok(vec![".github/actions/shared/s.sh".to_string()])
    );
    assert_eq!(
        reached(
            root,
            &step("|\n        cd ${GITHUB_ACTION_PATH}\n        sh sub/s.sh")
        ),
        Ok(vec![])
    );
}

#[test]
fn a_path_that_leaves_the_project_or_moves_again_escapes() {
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
    ] {
        assert!(reached(root, &step(run)).is_err(), "{run}");
    }
}
