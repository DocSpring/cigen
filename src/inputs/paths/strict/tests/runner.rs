//! A runner's script named by an expansion, a template or a glob is refused: nothing would place
//! the file it runs. Its arguments after the script, and a literal script after the workspace
//! root, are read.

use super::{moves, refused};

#[test]
fn a_runners_script_named_by_a_variable_is_refused() {
    for text in [
        "sh $D",
        "bash \"${S}\"",
        "dash \"$(cat which)\"",
        "/bin/bash -e $S",
        "bash -o pipefail $S",
        "bash -o \"$OPT\" x.sh",
        "bash -- $S",
        "bash -c \"$CMD\"",
        "sh -ec \"$CMD\"",
        "timeout 60 bash $S",
        "nohup sh $S arg",
        "python3 $F",
        "python3.12 -m $M",
        "node -r ./setup.js $S",
        "ruby tools/x.rb \"$S\"",
        "busybox sh $S",
        "sh tools/*.sh",
        // A template reads as a variable.
        "sh ${CIGEN_TEMPLATE}",
    ] {
        let why = refused(text).unwrap_or_else(|| panic!("{text} was read: {:?}", moves(text)));
        assert!(
            why.contains("a script named by a variable"),
            "{text}: {why}"
        );
    }
}

#[test]
fn a_named_script_and_its_arguments_are_read() {
    for text in [
        "sh tools/check.sh \"$ARG\" $X",
        "bash -e -o pipefail tools/check.sh $X",
        "bash -c 'echo $X'",
        "sh \"$GITHUB_WORKSPACE/tools/check.sh\"",
        "echo sh $D",
        "S=$D sh tools/check.sh",
    ] {
        assert_eq!(refused(text), None, "{text}: {:?}", moves(text));
    }
}
