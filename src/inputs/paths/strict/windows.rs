//! Windows scripts: PowerShell and cmd, read only as one plain command.

use super::Refusal;
use super::lex::{Kind, Token};

/// PowerShell and cmd have call and dot-source operators (`& (…)`, `. ./x.ps1`), script blocks
/// and methods that change directory (`$ExecutionContext.SessionState.Path.SetLocation`) this
/// grammar can't read, so their scripts are placed only when they're one plain command: literal
/// words on one line, with no operators, redirections or expansions.
pub(super) fn single_plain_command(tokens: &[Token]) -> Result<(), Refusal> {
    let mut lines = 0;
    let mut in_line = false;
    for token in tokens {
        match &token.kind {
            Kind::Newline => in_line = false,
            Kind::Word(word) if word.literal && !word.expands => {
                if !in_line {
                    lines += 1;
                    in_line = true;
                }
                if lines > 1 {
                    return Err((
                        "a PowerShell or cmd script of more than one command",
                        token.at,
                    ));
                }
            }
            _ => return Err(("a PowerShell or cmd script cigen can't read", token.at)),
        }
    }
    Ok(())
}
