use super::*;

fn github(base: &str, text: &str) -> Place {
    let rules = Rules::default();
    rules.directory(base, &rules.rooted(&unquote(text, false).unwrap()))
}

fn circleci(working_directory: &str, text: &str) -> Place {
    let rules = Rules::new(Some(working_directory));
    rules.directory("", &rules.rooted(&unquote(text, false).unwrap()))
}

fn inside(dir: &str) -> Place {
    Place::Inside(dir.to_string())
}

#[test]
fn resolves_dot_dot_inside_the_project() {
    assert_eq!(
        resolve("tools/sub", "../check.sh").as_deref(),
        Some("tools/check.sh")
    );
    assert_eq!(
        resolve("tools", "./check.sh").as_deref(),
        Some("tools/check.sh")
    );
    assert_eq!(resolve("tools", "../../outside"), None);
    assert_eq!(resolve("tools", ".."), None);
    assert_eq!(resolve("", "/etc/passwd"), None);
    assert_eq!(
        resolve("", ".\\tools\\check.ps1").as_deref(),
        Some("tools/check.ps1")
    );
    assert_eq!(
        resolve("web", &format!("{ROOT}/tools/check.sh")).as_deref(),
        Some("tools/check.sh")
    );
}

#[test]
fn places_directories_on_github() {
    assert_eq!(github("", "tools"), inside("tools"));
    assert_eq!(github("tools/sub", ".."), inside("tools"));
    assert_eq!(github("tools", ".."), inside(""));
    assert_eq!(github("", "."), inside(""));
    for workspace in [
        "${{ github.workspace }}/tools",
        "${{Github.Workspace}}/tools",
        "$GITHUB_WORKSPACE/tools",
        "\"${GITHUB_WORKSPACE}/tools\"",
        "\"$GITHUB_WORKSPACE\"/tools",
        "\"${{ github.workspace }}\"/tools",
    ] {
        assert_eq!(github("web", workspace), inside("tools"), "{workspace}");
    }
    // The workspace followed by anything cigen can't place is unplaced too.
    for unknown in [
        "~/x",
        "~",
        "/opt/x",
        "$HOME",
        "${HOME}/x",
        "$RUNNER_TEMP/x",
        "$RUNNER_TEMP/../workspace/a",
        "~/project/a",
        "${{ matrix.dir }}",
        "$DIR",
        "$HOMEDIR",
        "$(dirname $0)",
        "../outside",
        "ab*",
        "a/*/",
        "{a,b}",
        "a?",
        "[ab]",
        "C:/x",
        "\"$GITHUB_WORKSPACE/$D\"",
        "${{ github.workspace }}/${{ env.D }}",
        "${{ github.workspace }}/${{ matrix.package }}",
        "\"$GITHUB_WORKSPACE\"/a*",
        "",
    ] {
        assert_eq!(github("", unknown), Place::Unknown, "{unknown}");
    }
}

#[test]
fn places_directories_on_circleci() {
    for root in [
        "~/project/a",
        "$HOME/project/a",
        "\"$HOME\"/project/a",
        "/home/circleci/project/a",
    ] {
        assert_eq!(circleci("~/project", root), inside("a"), "{root}");
    }
    assert_eq!(circleci("~/repo", "~/repo/a"), inside("a"));
    assert_eq!(circleci("/home/circleci/repo", "$HOME/repo/a"), inside("a"));
    for unknown in [
        "~",
        "~/other",
        "$HOME",
        "/tmp/x",
        "~/projects/a",
        "$TMPDIR/x",
        "~/project/$D",
    ] {
        assert_eq!(circleci("~/project", unknown), Place::Unknown, "{unknown}");
    }
}

#[test]
fn splits_shell_words() {
    assert_eq!(
        shell_tokens(
            "cd \"a b\" && sh \"$DIR\"/x.sh; echo 'it''s' $(dirname \"$0\")",
            false
        ),
        [
            "cd",
            "a b",
            "&&",
            "sh",
            "$DIR/x.sh",
            ";",
            "echo",
            "its",
            "$(dirname \"$0\")"
        ]
    );
    assert_eq!(
        shell_tokens("(cd ${{ matrix.dir }} && make)\nls", false),
        ["(", "cd", "${{ matrix.dir }}", "&&", "make", ")", ";", "ls"]
    );
    assert_eq!(
        shell_tokens("cd a || exit 1 | tee log 2>&1 &>out & wait", false),
        [
            "cd", "a", "||", "exit", "1", "|", "tee", "log", "2>&1", "&>out", "&", "wait"
        ]
    );
    assert_eq!(
        shell_tokens(
            "cd a && \\\n  sh x.sh # cd elsewhere\n# cd b\necho a#b",
            false
        ),
        ["cd", "a", "&&", "sh", "x.sh", ";", "echo", "a#b"]
    );
}

#[test]
fn a_backslash_in_double_quotes_is_read_as_bash_reads_it() {
    // Before `"`, `\`, `$` or a backtick it stands for that character, before a newline it joins
    // the lines, and before anything else it is itself: the file bash runs is `tools\x.sh`.
    assert_eq!(
        shell_tokens(
            "sh \"tools\\x.sh\" \"a\\\"b\\\\c\\$d\\`e\" \"f\\\ng\"",
            false
        ),
        ["sh", "tools\\x.sh", "a\"b\\c$d`e", "fg"]
    );
}

#[test]
fn windows_shells_keep_backslashes_as_separators() {
    assert_eq!(
        shell_tokens("cd tools\\sub; & \".\\run.ps1\"", true),
        ["cd", "tools/sub", ";", "&", "./run.ps1"]
    );
    assert_eq!(unquote("tools\\sub", true).unwrap(), "tools/sub");
    assert_eq!(unquote("tools\\sub", false).unwrap(), "toolssub");
}

/// What the tokenizer reads as a here-doc, which only finding file names and steps the guard
/// passes still depend on.
#[test]
fn the_tokenizer_tells_here_docs_from_parameters_and_here_strings() {
    let here_doc = |text: &str| {
        shell_tokens(text, false)
            .iter()
            .any(|token| token.starts_with(shell::HERE_DOC))
    };
    // A CircleCI parameter closes on its own line, and its name is one word.
    assert!(!here_doc("cd << pipeline.parameters.dir >> && ls"));
    assert!(here_doc(
        "cat << pipeline.parameters.dir\nx >>\npipeline.parameters.dir\n"
    ));
    assert!(here_doc("cat << a b >> x\nbody\na\n"));
    assert!(here_doc("cat <<EOF\n>> x\nEOF\n"));
    // `<<<` is a here-string, at either of its `<<`s.
    assert!(!here_doc("cat <<<word\nbody\nword\n"));
    assert!(!here_doc("cat x<<<word\nbody\nword\n"));
    // A quote that never closes can't be unquoted.
    assert_eq!(unquote("'open", false), None);
    assert_eq!(unquote("'tools'/sub", false), Some("tools/sub".to_string()));
}

/// A template left in a directory (a CircleCI run step's `working_directory: << x >>`), or any
/// `<` or `>` (which the shell would read as a redirection), isn't a path cigen places.
#[test]
fn a_directory_holding_a_template_or_a_redirection_isnt_placed() {
    for text in [
        "<< pipeline.parameters.d >>",
        "tools/<x",
        "tools>x",
        "'a<b'",
    ] {
        assert_eq!(github("", text), Place::Unknown, "{text}");
    }
}
