use super::{escapes, file_escapes, runs_outside};
use std::fs;

/// An action directory holding the files the cases name, and a directory `sub`.
fn action_dir() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for file in [
        "run.sh",
        "scripts/run.sh",
        "a/b.sh",
        "c.sh",
        "d",
        "x",
        "a.txt",
        "sub/s.sh",
    ] {
        let path = dir.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "echo hi\n").unwrap();
    }
    dir
}

/// The metadata of a composite action whose one step is `step` (YAML lines under `- `).
fn composite(step: &str) -> serde_json::Value {
    let yaml = format!(
        "runs:\n  using: composite\n  steps:\n    - {}\n",
        step.replace('\n', "\n      ")
    );
    serde_json::to_value(serde_yaml::from_str::<serde_yaml::Value>(&yaml).unwrap()).unwrap()
}

#[test]
fn any_use_but_a_literal_file_escapes() {
    for step in [
        "run: sh ${{ github.action_path }}/../shared.sh",
        "run: sh ${{github.action_path}}/../../../shared/s.sh",
        "run: sh \"$GITHUB_ACTION_PATH\"/../../../shared/s.sh",
        "run: sh ${GITHUB_ACTION_PATH}/../x",
        "run: sh ${{ GITHUB.ACTION_PATH }}/..\\x",
        "working-directory: ${{ github.action_path }}\nrun: sh ../../../shared/s.sh",
        "env:\n  D: ${{ github.action_path }}\nrun: cd \"$D\" && cd .. && sh x",
        // From the review of #169's second round.
        "run: sh ${{ github['action_path'] }}/../../../shared/s.sh",
        "run: sh ${{ github['action_path'] }}/run.sh",
        "run: sh \"$(dirname \"$(dirname \"$GITHUB_ACTION_PATH\")\")/shared/s.sh\"",
        "run: sh \"${GITHUB_ACTION_PATH%/*/*/*}/shared/s.sh\"",
        "run: sh \"${GITHUB_ACTION_PATH#/}\"",
        // Copied into another variable first, then trimmed.
        "run: D=$GITHUB_ACTION_PATH; sh \"${D%/*/*/*}/shared/s.sh\"",
        "run: D=.; sh \"$GITHUB_ACTION_PATH/$D$D/$D$D/$D$D/shared/s.sh\"",
        "run: sh \"$GITHUB_ACTION_PATH/$UP/$UP/$UP/shared/s.sh\"",
        "run: sh \"$GITHUB_ACTION_PATH\"/$UP/x",
        "run: sh \"${{ github.action_path }}/${{ inputs.rel }}/s.sh\"",
        "run: sh \"${{ github.action_path }}/run.sh\" ${{ inputs.args }}",
        "run: sh `echo $GITHUB_ACTION_PATH`/x",
        "run: sh $(realpath $GITHUB_ACTION_PATH)/x",
        "run: sh \"${{ format('{0}/x', github.action_path) }}\"",
        // From the third review: the path handed on bare, to a command, a later step or an output.
        "run: P=$(echo \"$GITHUB_ACTION_PATH\" | sed 's|/[^/]*/[^/]*/[^/]*$||'); sh \"$P/shared/s.sh\"",
        "run: echo \"AP=$GITHUB_ACTION_PATH\" >> \"$GITHUB_ENV\"",
        "run: echo \"d=$GITHUB_ACTION_PATH\" >> \"$GITHUB_OUTPUT\"",
        "run: cd \"$GITHUB_ACTION_PATH\" && npm ci",
        "run: npm ci\nworking-directory: ${{ github.action_path }}",
        "run: X=$GITHUB_ACTION_PATH/run.sh; sh \"$X\"",
        "run: sh \"$GITHUB_ACTION_PATH\"/run.sh",
        "run: sh $GITHUB_ACTION_PATH/*.sh",
        "run: sh $GITHUB_ACTION_PATH/",
        "run: sh $GITHUB_ACTION_PATH/run.sh\"x\"",
        "run: cat $GITHUB_ACTION_PATH/a.txt>out",
        // From the fourth review: a literal directory, then a path from there, and a literal
        // that names nothing, or the variable in a case the shell doesn't set.
        "run: cd \"$GITHUB_ACTION_PATH/sub\" && cd \"$UP/shared\" && sh s.sh",
        "run: sh s.sh\nworking-directory: ${{ github.action_path }}/sub",
        "run: pushd $GITHUB_ACTION_PATH/sub",
        "run: sh $GITHUB_ACTION_PATH/missing.sh",
        "run: sh $Github_Action_Path/run.sh",
    ] {
        let dir = action_dir();
        assert!(escapes(&composite(step), dir.path()).is_some(), "{step}");
    }
}

#[test]
fn a_literal_file_under_the_action_path_is_hashed() {
    for step in [
        "run: sh ${{ github.action_path }}/run.sh",
        "run: sh \"$GITHUB_ACTION_PATH/scripts/run.sh\" --flag $OTHER",
        "run: sh ${GITHUB_ACTION_PATH}/run.sh",
        "run: sh '${{ github.action_path }}/a/b.sh'; sh $GITHUB_ACTION_PATH/c.sh && sh $GITHUB_ACTION_PATH/d",
        // Without the action path, a step's paths are the workspace's, which cigen reads.
        "run: sh ../shared.sh ${{ inputs.x }}",
        "run: echo ... a..b {1..3} $GITHUB_ACTION_PATH/x",
        "run: sh ${{ GITHUB.Action_Path }}/run.sh",
    ] {
        let dir = action_dir();
        assert!(escapes(&composite(step), dir.path()).is_none(), "{step}");
    }
    // The whole action is read at once: an input in another step counts.
    let two = "runs: {using: composite, steps: [{run: 'sh ${{ github.action_path }}/run.sh'}, {run: 'echo ${{ inputs.x }}'}]}";
    let two =
        serde_json::to_value(serde_yaml::from_str::<serde_yaml::Value>(two).unwrap()).unwrap();
    assert!(escapes(&two, action_dir().path()).is_some());
}

/// Outside the steps too: an input's default, or a Docker action's arguments.
#[test]
fn the_metadata_outside_the_steps_is_read_as_well() {
    for yaml in [
        "inputs: {p: {default: '${{ github.action_path }}/..'}}\nruns: {using: composite, steps: [{run: 'sh ${{ inputs.p }}/x'}]}",
        "runs: {using: docker, image: Dockerfile, args: ['${{ github.action_path }}/../x']}",
    ] {
        let value =
            serde_json::to_value(serde_yaml::from_str::<serde_yaml::Value>(yaml).unwrap()).unwrap();
        assert!(escapes(&value, action_dir().path()).is_some(), "{yaml}");
    }
}

/// The action's own files: the same rule, and anything that finds a file's own place.
#[test]
fn a_file_that_computes_a_path_escapes() {
    let dir = action_dir();
    for text in [
        ". \"$GITHUB_ACTION_PATH/../../../shared/s.sh\"",
        ". ../shared/s.sh",
        "cd \"$GITHUB_ACTION_PATH/sub\"",
        ". \"$(dirname \"$0\")/s.sh\"",
        ". \"${BASH_SOURCE%/*}/s.sh\"",
        "require(path.join(__dirname, 'x'))",
        "const here = new URL('.', import.meta.url)",
        "require('../../shared')",
        "import x from '../x.js'",
        "fs.readFileSync(__filename)",
    ] {
        assert!(file_escapes(text, dir.path()), "{text}");
    }
    for text in [
        "echo hi",
        "cat \"$GITHUB_ACTION_PATH/a.txt\"",
        "const x = [...a]; for i in {1..3}; do :; done",
        "require('./lib')",
    ] {
        assert!(!file_escapes(text, dir.path()), "{text}");
    }
}

#[test]
fn a_script_or_dockerfile_outside_the_directory_escapes() {
    let runs = |yaml: &str| {
        serde_json::to_value(serde_yaml::from_str::<serde_yaml::Value>(yaml).unwrap()).unwrap()
    };
    for yaml in [
        "{using: node20, main: ../../../shared/index.js}",
        "{using: node20, main: dist/index.js, post: ../post.js}",
        "{using: node20, main: dist/../../x.js}",
        "{using: docker, image: ../../../shared/Dockerfile}",
        "{using: docker, image: /etc/Dockerfile}",
        "{using: node20, main: .}",
        "{using: node20, main: [x]}",
    ] {
        assert!(runs_outside(&runs(yaml)).is_some(), "{yaml}");
    }
    for yaml in [
        "{using: node20, main: dist/index.js, pre: ./setup.js}",
        "{using: docker, image: Dockerfile}",
        "{using: docker, image: 'docker://alpine:3'}",
        "{using: composite, steps: []}",
    ] {
        assert!(runs_outside(&runs(yaml)).is_none(), "{yaml}");
    }
}
