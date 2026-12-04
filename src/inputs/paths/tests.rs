use super::*;

fn github(base: &str, text: &str) -> Place {
    let rules = Rules::default();
    rules.directory(base, &rules.rooted(&unquote(text, false)))
}

fn circleci(working_directory: &str, text: &str) -> Place {
    let rules = Rules::new(Some(working_directory));
    rules.directory("", &rules.rooted(&unquote(text, false)))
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
            ";",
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
        ["(", "cd", "${{ matrix.dir }}", ";", "make", ")", ";", "ls"]
    );
    assert_eq!(
        shell_tokens("cd a || exit 1 | tee log 2>&1 &>out & wait", false),
        [
            "cd", "a", "||", "exit", "1", "|", "tee", "log", "2>&1", "&>out", "|", "wait"
        ]
    );
}

#[test]
fn windows_shells_keep_backslashes_as_separators() {
    assert_eq!(
        shell_tokens("cd tools\\sub; & \".\\run.ps1\"", true),
        ["cd", "tools/sub", ";", "|", "./run.ps1"]
    );
    assert_eq!(unquote("tools\\sub", true), "tools/sub");
    assert_eq!(unquote("tools\\sub", false), "toolssub");
}

fn moves(text: &str) -> Vec<Move> {
    cd_moves(&shell_tokens(text, false), false)
}

fn cd(target: &str) -> Move {
    Move::Cd(target.to_string())
}

fn lost(text: &str) -> Move {
    Move::Lost(text.to_string())
}

#[test]
fn finds_each_move_in_order() {
    assert_eq!(
        moves("cd tools && sh check.sh; pushd ./web/app; popd"),
        [cd("tools"), Move::Push("./web/app".into()), Move::Pop]
    );
    assert_eq!(moves("cd -P a && cd -L -- b"), [cd("a"), cd("b")]);
    assert_eq!(moves("cd - && cd\nls"), [Move::Back, cd("~")]);
    assert_eq!(moves("(cd \"a b\")"), [Move::Open, cd("a b"), Move::Close]);
    assert_eq!(
        moves("cd \"$(git rev-parse --show-toplevel)\" && cd \"$(git log)\""),
        [cd(ROOT), cd("$(git log)")]
    );
    assert_eq!(moves("cd a || exit 1"), [cd("a")]);
    assert_eq!(moves("if cd a; then make; fi"), [cd("a")]);
    assert_eq!(moves("echo cd is fine; git commit -m done"), [lost("cd")]);
    assert_eq!(moves("mkdir -p build && cd build"), [cd("build")]);
    assert_eq!(
        moves("case \"$(uname)\" in\n  Linux) os=linux ;;\n  (*) os=other ;;\nesac\ncd tools"),
        [cd("tools")]
    );
    assert_eq!(moves("case $X in a) cd tools ;; esac"), [lost("cd tools")]);
}

#[test]
fn moves_cigen_doesnt_follow_are_lost() {
    for (text, written) in [
        ("bash -c 'cd a && sh x.sh'", "cd a && sh x.sh"),
        ("sh -c \"cd a; sh x.sh\"", "cd a; sh x.sh"),
        ("x=$(cd a && sh x.sh)", "x=$(cd a && sh x.sh)"),
        ("y=`cd a; pwd`", "y=`cd a; pwd`"),
        ("cd a | cat", "cd a"),
        ("ls | cd a", "cd a"),
        ("cd a & wait", "cd a"),
        ("cd a || cd b", "cd a"),
        ("pushd", "pushd"),
        ("pushd +1", "pushd +1"),
        ("popd -n", "popd -n"),
        ("cd a b", "cd a b"),
    ] {
        assert_eq!(moves(text).first(), Some(&lost(written)), "{text}");
    }
    assert_eq!(
        cd_moves(&shell_tokens("Set-Location tools", true), true),
        [lost("Set-Location")]
    );
    assert_eq!(
        cd_moves(&shell_tokens("CD tools\\sub; cd /d C:\\x", true), true),
        [cd("tools/sub"), cd("C:/x")]
    );
}
