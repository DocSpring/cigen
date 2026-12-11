//! What a glob can't mean, refused with the fix: a leading `!`, which would exclude in
//! gitignore but matches nothing here, and a `\` that is more likely a Windows separator than
//! an escape.

use super::bang;
use anyhow::{Result, bail};
use std::path::PathBuf;

/// The error for a glob globset can't parse, with the `/` hint when it has a `\`.
pub(super) fn invalid_glob(pattern: &str) -> String {
    if pattern.contains('\\') {
        format!(
            "`{pattern}` isn't a valid glob: if `\\` is a Windows separator, separate directories \
             with `/` (`{}`)",
            with_slashes(pattern)
        )
    } else {
        format!("`{pattern}` isn't a valid glob")
    }
}

/// `pattern` with each run of `\` made one `/`: the spelling an error suggests.
fn with_slashes(pattern: &str) -> String {
    let mut out = String::with_capacity(pattern.len());
    for c in pattern.chars() {
        if c != '\\' {
            out.push(c);
        } else if !out.ends_with('/') {
            out.push('/');
        }
    }
    out
}

/// Refuses a pattern with a `\` that matches no files. `\*`, `\?`, `\[` and the rest are
/// escapes, but `src\*.rs` or `docs\[guide]` is far more often a Windows path than a literal
/// `*`, and as an escape it matches nothing: a false skip. A real escape names a file that
/// exists (`docs/\[x\].md`).
pub fn check_matched(pattern: &str, files: &[PathBuf]) -> Result<()> {
    if pattern.contains('\\') && files.is_empty() {
        bail!(
            "`{pattern}` has a `\\` and matches no files: it looks like a Windows path, so \
             separate directories with `/` (`{}`)",
            with_slashes(pattern)
        );
    }
    Ok(())
}

/// Refuses what a pattern can't mean: a leading `!` (`check_exclude`), or a `\` that doesn't
/// escape anything (`check_separators`).
pub fn check_pattern(pattern: &str) -> Result<()> {
    check_exclude(pattern)?;
    check_separators(pattern)
}

/// Refuses a pattern starting with `!`. In gitignore it's an exclude, but here it would be a
/// pattern of its own that matches nothing while the config reads as if those files were left
/// out. A job's inputs and input groups have their own key for excludes (`check_input_pattern`);
/// other globs (`unclaimed`, `hash --pattern`) can't exclude at all.
pub fn check_exclude(pattern: &str) -> Result<()> {
    if pattern.starts_with('!') {
        bail!(
            "`{pattern}` starts with `!`, which would exclude files in gitignore but matches \
             nothing here, where a glob can't leave files out: remove it, or write `/{pattern}` \
             for a root file whose name starts with `!`"
        );
    }
    Ok(())
}

/// `check_pattern` for a job's inputs or an input group, whose `!` error points at the
/// `{ include, exclude }` form (#346).
pub fn check_input_pattern(pattern: &str) -> Result<()> {
    if let Some(rest) = pattern.strip_prefix('!') {
        bail!(
            "`{pattern}` starts with `!`, which would exclude files in gitignore but matches \
             nothing here: write the inputs as `{{ include: [...], exclude: ['{rest}'] }}`"
        );
    }
    check_separators(pattern)
}

/// Refuses a `\` that doesn't escape a glob metacharacter (`\*`, `\?`, `\[`, `\]`, `\{`, `\}`).
/// In a glob `\` escapes the next character, so `docs\guide` (a Windows path) is `docsguide`
/// and silently matches nothing: a false skip. `\**` is refused too (it's `docs\**` with
/// Windows' separator), and so is `\\`, a literal `\`, which no file on Windows can have. An
/// escape that matches nothing is refused by `check_matched`.
pub fn check_separators(pattern: &str) -> Result<()> {
    let mut chars = pattern.char_indices().peekable();
    // Inside `[...]`, where a leading `!` negates the class.
    let mut in_class = false;
    while let Some((at, c)) = chars.next() {
        match c {
            '[' => in_class = true,
            ']' => in_class = false,
            _ => {}
        }
        if c != '\\' {
            continue;
        }
        let escapes = match chars.next().map(|(_, next)| next) {
            Some('*') => chars.peek().map(|(_, next)| *next) != Some('*'),
            Some('?' | '[' | ']' | '{' | '}' | ',') => true,
            Some('!') => return Err(bang::escaped_bang(pattern, at, in_class)),
            _ => false,
        };
        if !escapes {
            bail!(
                "`{pattern}` has a `\\`, which escapes the next character in a glob: separate \
                 directories with `/`, on Windows too (`{}`)",
                with_slashes(pattern)
            );
        }
    }
    Ok(())
}
