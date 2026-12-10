//! #621: a folder a download filled holds what cigen didn't see. Within one step any command after
//! a download refuses already, so these test the folders noted and matched; `tests/written_folders.rs`
//! tests them across steps.

use super::super::carried::folders::{folders, names_folder};

#[test]
fn the_folders_between_a_temporary_root_and_a_file_are_noted() {
    assert_eq!(folders("\"$RUNNER_TEMP/dl/x.sh\""), ["RUNNER_TEMP/dl"]);
    assert_eq!(
        folders("${RUNNER_TEMP}/a/b/x.sh"),
        ["RUNNER_TEMP/a", "RUNNER_TEMP/a/b"]
    );
    assert_eq!(folders("/tmp/dl/x.sh"), ["/tmp/dl"]);
    // The root itself, a file directly in it, a climb and a path elsewhere note nothing.
    for path in [
        "$RUNNER_TEMP/x.sh",
        "/tmp/x.sh",
        "/tmp/a/../x.sh",
        "/opt/dl/x.sh",
        "dl/x.sh",
    ] {
        assert!(folders(path).is_empty(), "{path}");
    }
}

#[test]
fn a_word_naming_a_folder_or_under_it_matches() {
    let noted = folders("$RUNNER_TEMP/dl/x.sh");
    for text in [
        "\"$RUNNER_TEMP/dl\"",
        "${RUNNER_TEMP}/dl",
        "$RUNNER_TEMP/dl/",
        "--dir=$RUNNER_TEMP/dl/sub",
    ] {
        assert!(names_folder(&noted, text), "{text}");
    }
    for text in [
        "$RUNNER_TEMP",
        "$RUNNER_TEMP/dl2",
        "$RUNNER_TEMP/other",
        "/tmp/dl",
        "dl",
    ] {
        assert!(!names_folder(&noted, text), "{text}");
    }
}
