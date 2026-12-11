//! Windows: backslashes as separators, and PowerShell and cmd scripts read only as one plain
//! command.

use super::super::{Move::*, Rules, strict_moves};

#[test]
fn windows_reads_backslashes_as_separators() {
    assert_eq!(
        strict_moves("CD tools\\sub", true, &Rules::default()),
        [Cd("tools/sub".into()), End]
    );
    let script = strict_moves("cd a; ./x.ps1", true, &Rules::default());
    assert!(matches!(script.as_slice(), [Unreadable(_)]), "{script:?}");
}

#[test]
fn powershell_and_cmd_scripts_are_read_only_as_one_plain_command() {
    let windows = |text: &str| strict_moves(text, true, &Rules::default());
    assert_eq!(windows("npm test\n"), [Command, End]);
    for text in [
        "& ('Set-Loc'+'ation') tools; bash check.sh",
        ". ./tools/enter.ps1",
        "$ExecutionContext.SessionState.Path.SetLocation('tools')",
        "npm ci\nnpm test",
        "for %%d in (tools) do %%~fd\\..\\check.cmd",
        // A script block, which bash would leave as text (`plain_braces.rs`).
        "echo x{name}y",
        "Invoke-Command -ScriptBlock{x}",
    ] {
        assert!(
            matches!(windows(text).as_slice(), [Unreadable(_)]),
            "{text}: {:?}",
            windows(text)
        );
    }
}
