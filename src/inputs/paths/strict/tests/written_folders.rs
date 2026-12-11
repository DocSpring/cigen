//! #621: a folder a download filled holds what cigen didn't see. Within one step any command after
//! a download refuses already, so these test the folders noted and matched; `tests/written_folders.rs`
//! tests them across steps.

use super::super::carried::folders::{folders, names_folder, written_folders};
use super::super::carried::unseen::unseen_source;

#[test]
fn the_folders_between_a_temporary_root_and_a_file_are_noted() {
    assert_eq!(folders("\"$RUNNER_TEMP/dl/x.sh\""), ["runner_temp/dl"]);
    assert_eq!(
        folders("${RUNNER_TEMP}/a/b/x.sh"),
        ["runner_temp/a", "runner_temp/a/b"]
    );
    assert_eq!(folders("/tmp/dl/x.sh"), ["/tmp/dl"]);
    // `//` and `.` parts don't hide a folder (#635's review).
    assert_eq!(folders("\"$RUNNER_TEMP/./dl/x.sh\""), ["runner_temp/dl"]);
    // Case and macOS's `/private/tmp` don't either (#635's second review).
    assert_eq!(folders("/private/tmp/DL/x.sh"), ["/tmp/dl"]);
    assert_eq!(folders("//tmp//dl/x.sh"), ["/tmp/dl"]);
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
        // Spellings that name it all the same (#635's review), and the root, which a script may
        // walk into `dl/` from.
        "\"$RUNNER_TEMP//dl\"",
        "\"$RUNNER_TEMP/./dl\"",
        "-d$RUNNER_TEMP/dl",
        "-I${RUNNER_TEMP}/dl/include",
        "@$RUNNER_TEMP/dl/args",
        "$RUNNER_TEMP",
        "\"$RUNNER_TEMP/\"",
    ] {
        assert!(names_folder(&noted, text), "{text}");
    }
    for text in ["$RUNNER_TEMP/dl2", "$RUNNER_TEMP/other", "/tmp/dl", "dl"] {
        assert!(!names_folder(&noted, text), "{text}");
    }
    let noted = folders("/tmp/dl/x.sh");
    for text in [
        "/tmp//dl",
        "/tmp/./dl",
        "//tmp/dl",
        "-C/tmp/dl",
        "-I/tmp/dl",
        "@/tmp/dl/args",
        "/tmp",
        "/tmp/",
    ] {
        assert!(names_folder(&noted, text), "{text}");
    }
    for text in [
        "/tmp/dl2",
        "/tmp/other/x",
        "--dir=/tmp/other",
        "src/tmp/dl",
        "/var/tmp/dl",
    ] {
        assert!(!names_folder(&noted, text), "{text}");
    }
}

#[test]
fn a_climb_a_macos_spelling_or_an_expression_names_the_folder() {
    // #635's second review.
    let noted = folders("/tmp/dl/x.sh");
    for text in [
        "/tmp/x/../dl",
        "/tmp/../tmp/dl",
        "/tmp/DL",
        "/TMP/dl",
        "/private/tmp/dl",
        "/private/tmp",
    ] {
        assert!(names_folder(&noted, text), "{text}");
    }
    for text in ["/private/tmp/other", "/var/../etc/x", "/private/var/tmp/dl"] {
        assert!(!names_folder(&noted, text), "{text}");
    }
    let noted = folders("$RUNNER_TEMP/dl/x.sh");
    for text in [
        "${{ runner.temp }}/dl",
        "\"${{ runner.temp }}/dl\"",
        "\"${{runner.temp}}\"/dl",
        "${{ runner.temp }}",
        "${{ env.RUNNER_TEMP }}/dl/x",
    ] {
        assert!(names_folder(&noted, text), "{text}");
    }
    assert!(!names_folder(&noted, "${{ runner.temp }}/other"));
}

#[test]
fn a_write_notes_its_project_folders_their_parents_and_the_root() {
    assert_eq!(
        written_folders("tools/dl/x.sh", true),
        [
            "github_workspace/",
            "github_workspace/tools",
            "github_workspace/tools/dl",
            "github_workspace/dl"
        ]
    );
    assert_eq!(written_folders("x.sh", true), ["github_workspace/"]);
    assert_eq!(
        written_folders("\"$GITHUB_WORKSPACE/dl/x.sh\"", true),
        ["github_workspace/", "github_workspace/dl"]
    );
    assert_eq!(written_folders("/tmp/dl/x.sh", true), ["/tmp/dl"]);
    assert!(folders("dl/x.sh").is_empty());
    let noted = written_folders("tools/dl/x.sh", true);
    for text in [
        "tools/dl",
        "./tools/dl/",
        "dl",
        "sub/dl",
        "\"$GITHUB_WORKSPACE/tools/dl\"",
        "${{ github.workspace }}/tools/dl",
        ".",
        "./",
        // The root's other spellings (#635's fourth review).
        "./.",
        ".//",
        "././",
        "\"./.\"",
        "$GITHUB_WORKSPACE",
        "\"${GITHUB_WORKSPACE}/\"",
        "${{ github.workspace }}",
        "../dl",
        // A parent, which a script may walk down from (#635's third review).
        "tools",
        "./tools/",
        // A short option's value attached (`perl -Idl`, `gcc -Idl`, `-Ddl`).
        "-Idl",
        "-Itools/dl",
        "-Ddl",
    ] {
        assert!(names_folder(&noted, text), "{text}");
    }
    for text in [
        "tools/check.sh",
        "tools/dl/y.sh",
        "-Isrc",
        "dl2",
        "src",
        "/opt/dl",
        "$HOME/dl",
        "make",
        "-la",
        "{}",
    ] {
        assert!(!names_folder(&noted, text), "{text}");
    }
}

#[test]
fn a_write_the_hash_covers_notes_its_folder_but_not_the_root_or_parents() {
    assert_eq!(
        written_folders("tools/dl/x.sh", false),
        ["github_workspace/tools/dl", "github_workspace/dl"]
    );
    assert!(written_folders(".env", false).is_empty());
    let noted = written_folders("tools/dl/x.sh", false);
    for text in ["dl", "tools/dl", "./tools/dl/"] {
        assert!(names_folder(&noted, text), "{text}");
    }
    for text in [".", "./.", "$GITHUB_WORKSPACE", "tools"] {
        assert!(!names_folder(&noted, text), "{text}");
    }
}

#[test]
fn content_from_outside_the_project_or_a_server_is_unseen() {
    for (name, texts) in [
        ("cat", &["/tmp/x.sh"][..]),
        ("dd", &["if=/tmp/x.sh", "of=dl/x.sh"]),
        ("cp", &["~/x.sh"]),
        ("cp", &["\"$DIR/x.sh\""]),
        ("scp", &["host:/x.sh"]),
        ("rsync", &["user@host:x.sh"]),
        ("curl", &[]),
        ("tee", &["dl/x.sh"]),
        ("python3", &["-c", "x", "https://example.com/x"]),
        // #635's fifth review: a program that reads the network, another machine, a container
        // or another git ref, whatever its words.
        ("gh", &["api", "repos/o/r/contents/x.sh"]),
        ("git", &["show", "origin/main:x.sh"]),
        ("git", &["-C", "sub", "cat-file", "-p", "origin/main:x"]),
        ("git", &["archive", "origin/main"]),
        ("git", &["fetch", "origin"]),
        ("git", &["ls-remote", "--tags"]),
        ("git", &["log", "origin/main..HEAD"]),
        ("git", &["rev-parse", "@{u}"]),
        ("git", &["diff", "FETCH_HEAD"]),
        ("git", &["show", "refs/remotes/upstream/main:x"]),
        // #635's seventh review: any revision but the commit being tested, a ref sweep, or a
        // server.
        ("git", &["diff", "HEAD~1"]),
        ("git", &["show", "HEAD^:x"]),
        ("git", &["show", "main:x"]),
        ("git", &["show", "refs/heads/x:y"]),
        ("git", &["show", "fork/main:x"]),
        ("git", &["show", "v1.0:x"]),
        ("git", &["diff", "ORIG_HEAD"]),
        ("git", &["show", "MERGE_HEAD:x"]),
        ("git", &["log", "--all"]),
        ("git", &["log", "--remotes=origin"]),
        ("git", &["describe", "--tags"]),
        ("git", &["archive", "--remote=git@host:r", "HEAD"]),
        ("git", &["lfs", "pull"]),
        ("git", &["lfs", "fetch"]),
        ("git", &["remote", "show", "origin"]),
        ("git", &["remote", "update"]),
        ("git", &["for-each-ref"]),
        ("aws", &["s3", "cp", "s3://b/x", "-"]),
        ("gcloud", &["secrets", "versions", "access", "latest"]),
        ("az", &["keyvault", "secret", "show"]),
        ("gsutil", &["cat", "gs://b/x"]),
        ("docker", &["run", "--rm", "img", "cat", "/x"]),
        ("podman", &["exec", "c", "cat", "/x"]),
        ("kubectl", &["get", "cm", "x", "-o", "yaml"]),
        ("ssh", &["host", "cat", "x"]),
        ("nc", &["host", "80"]),
        ("http", &["GET", "example.com/x"]),
        // A word holding a value cigen doesn't see.
        ("printf", &["%s", "\"$SCRIPT\""]),
        ("echo", &["\"$SCRIPT\""]),
        ("echo", &["${SCRIPT}"]),
        ("echo", &["${{ secrets.SCRIPT }}"]),
        ("echo", &["\"$(date)\""]),
        ("echo", &["$1"]),
        ("cargo", &["test", "--features", "$FEATURES"]),
    ] {
        assert!(unseen_source(name, texts), "{name} {texts:?}");
    }
    for (name, texts) in [
        ("cp", &[".env.example"][..]),
        ("cp", &["\"$GITHUB_WORKSPACE/a.sh\""]),
        ("echo", &["ok"]),
        ("echo", &["name: x"]),
        ("cargo", &["test"]),
        ("cat", &["/dev/null"]),
        // The same families given only what the checkout holds.
        ("git", &["status", "--short"]),
        ("git", &["ls-files"]),
        // #635's sixth review: the checkout being tested, read any way.
        ("git", &["rev-parse", "HEAD"]),
        ("git", &["log", "-1", "--format=%H"]),
        ("git", &["show", "HEAD:x"]),
        ("git", &["-C", "sub", "cat-file", "-p", "HEAD:x"]),
        ("git", &["archive", "HEAD"]),
        ("git", &["show", "HEAD^{tree}"]),
        ("git", &["show", "@:x"]),
        ("git", &["show", "abc1234:x"]),
        ("git", &["show", ":x"]),
        ("git", &["log", "--", "origin/x"]),
        ("git", &["log", "--grep=upstream"]),
        ("git", &["show", "HEAD:src/origin/x"]),
        ("git", &["rev-parse", "--abbrev-ref", "HEAD"]),
        ("git", &["log", "-n", "5", "--format", "%H"]),
        ("docker", &["build", "."]),
        ("echo", &["\"$GITHUB_WORKSPACE/x\""]),
        ("echo", &["${PWD}/x"]),
        ("echo", &["costs", "$"]),
        ("printf", &["%s\\n", "ok"]),
    ] {
        assert!(!unseen_source(name, texts), "{name} {texts:?}");
    }
}
