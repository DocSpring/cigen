//! `actions/github-script`'s `script` is JavaScript the action's Node runtime runs, never shell
//! (#666), so it isn't read for moves or the paths it names. A script that may read or run a
//! project file (`require`, `import`, `fs`, `exec`, `glob`) is refused, and so is one an
//! expression may add code to: an expression outside a string literal, whose value cigen can't
//! see.

use super::{Starts, Walk};
use anyhow::Result;
use once_cell::sync::Lazy;
use regex::Regex;
use serde_json::{Map, Value};

/// What lets a script read or run a file: a module loaded, Node's file system, a process
/// started, a glob walked, a file copied or moved, or code built from text.
static READS_FILES: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"\brequire\s*\(|\bimport\b|\bfs\b|\breadFile|\bexec|\bspawn|\bchild_process\b|\bglob\b|\bio\s*\.|\beval\s*\(|\bFunction\s*\(",
    )
    .expect("a valid regex")
});

impl Walk<'_> {
    /// Reads `with`, the inputs of a step that uses `actions/github-script`: every input but
    /// `script` as any action's, and `script` as JavaScript.
    pub(super) fn github_script(
        &mut self,
        with: &Map<String, Value>,
        starts: &Starts,
    ) -> Result<()> {
        let mut rest = Map::new();
        for (key, value) in with {
            // Keys in any case, as GitHub matches them (#668).
            match (key.to_ascii_lowercase().as_str(), value) {
                ("script", Value::String(script)) => {
                    if let Some(why) = refused(script) {
                        self.unplaced.insert(why);
                    }
                }
                _ => {
                    rest.insert(key.clone(), value.clone());
                }
            }
        }
        self.value(&Value::Object(rest), starts)
    }
}

/// Whether `uses` is `actions/github-script`, at any ref.
pub(super) fn is_github_script(map: &Map<String, Value>) -> bool {
    map.get("uses")
        .and_then(Value::as_str)
        .is_some_and(|uses| crate::action_inputs::is_action(uses, "actions/github-script"))
}

/// Why cigen can't tell what `script` reads, if it can't.
fn refused(script: &str) -> Option<String> {
    if let Some(found) = READS_FILES.find(script) {
        return Some(format!(
            "an `actions/github-script` script that may read a project file (`{}`)",
            found.as_str().trim_end_matches(['(', ' ', '.'])
        ));
    }
    match code_expression(script) {
        Ok(None) => None,
        Ok(Some(expression)) => Some(format!(
            "an `actions/github-script` script with `{expression}` outside a string, a value \
             cigen can't see that may add code"
        )),
        Err(why) => Some(format!("an `actions/github-script` script with {why}")),
    }
}

/// The first `${{ … }}` in `script` that stands in code, not in a string literal or a comment,
/// or why cigen can't tell where its strings and comments end.
fn code_expression(script: &str) -> Result<Option<&str>, &'static str> {
    Ok(match code(script, 0, false)? {
        Scanned::Expression(expression) => Some(expression),
        Scanned::To(_) => None,
    })
}

/// What scanning from a place in a script found.
enum Scanned<'a> {
    /// An expression in code.
    Expression(&'a str),
    /// Nothing, up to this index.
    To(usize),
}

/// Scans code from `index`: to the end of `script`, or, `nested` in a template literal's
/// `${ … }`, past the `}` that closes it.
fn code(script: &str, mut index: usize, nested: bool) -> Result<Scanned<'_>, &'static str> {
    let bytes = script.as_bytes();
    let mut depth = 0usize;
    while index < bytes.len() {
        let rest = &script[index..];
        if rest.starts_with("${{") {
            let end = rest.find("}}").map_or(rest.len(), |end| end + 2);
            return Ok(Scanned::Expression(&rest[..end]));
        }
        if rest.starts_with("//") {
            index += rest.find('\n').unwrap_or(rest.len());
            continue;
        }
        if let Some(comment) = rest.strip_prefix("/*") {
            index += 2 + comment.find("*/").ok_or("a comment that never closes")? + 2;
            continue;
        }
        match bytes[index] {
            b'{' => depth += 1,
            b'}' if nested && depth == 0 => return Ok(Scanned::To(index + 1)),
            b'}' => depth = depth.saturating_sub(1),
            quote @ (b'\'' | b'"') => {
                index += 1;
                loop {
                    match bytes.get(index) {
                        // A newline ends neither kind of quote in JavaScript: what follows is
                        // cigen's guess, so it's refused.
                        None | Some(b'\n') => return Err("a string that never closes"),
                        Some(b'\\') => index += 2,
                        Some(&c) if c == quote => break,
                        Some(_) => index += 1,
                    }
                }
            }
            b'`' => match template(script, index + 1)? {
                Scanned::To(end) => {
                    index = end;
                    continue;
                }
                found => return Ok(found),
            },
            _ => {}
        }
        index += 1;
    }
    if nested {
        return Err("a template literal's `${` that never closes");
    }
    Ok(Scanned::To(index))
}

/// Scans a template literal from `index`, just after its backtick, to just after the one that
/// closes it. An expression in its text is a string's; one in a `${ … }` is code's.
fn template(script: &str, mut index: usize) -> Result<Scanned<'_>, &'static str> {
    let bytes = script.as_bytes();
    loop {
        let rest = &script[index.min(script.len())..];
        match bytes.get(index) {
            None => return Err("a template literal that never closes"),
            Some(b'\\') => index += 2,
            Some(b'`') => return Ok(Scanned::To(index + 1)),
            Some(b'$') if rest.starts_with("${{") => index += 3,
            Some(b'$') if rest.starts_with("${") => match code(script, index + 2, true)? {
                Scanned::To(end) => index = end,
                found => return Ok(found),
            },
            Some(_) => index += 1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::refused;

    #[test]
    fn a_script_that_reads_no_file_is_read() {
        for script in [
            "// Don't comment twice.\ngithub.rest.issues.createComment({ body: 'hi' })",
            "const note = \"it's done\";\ncore.info(note);",
            "core.setOutput('n', `${{ github.run_number }}`)",
            "core.info('${{ github.event.pull_request.title }}')",
            "/* it's */ core.info(\"${{ inputs.name }}\")",
            "core.info(`a\nb`)",
            "core.setOutput('n', `${context.runNumber}`)",
            "core.info(`${a ? 'x' : `y${b}`} and ${{ github.sha }}`)",
            "core.info({ a: '}' })",
        ] {
            assert_eq!(refused(script), None, "{script}");
        }
    }

    #[test]
    fn a_script_that_may_read_a_file_is_refused() {
        for script in [
            "const x = require('./x.js')",
            "const x = require ('./x.js')",
            "const { a } = await import('./x.js')",
            "const fs = globalThis.fs; fs.readFileSync('x')",
            "await exec.exec('./tools/x.sh')",
            "const g = await glob.create('src/**')",
            "await io.cp('a', 'b')",
            "require('child_process').execSync('make')",
            "eval(core.getInput('code'))",
            "new Function('return 1')()",
            // An expression in code: its value may be code that reads a file.
            "${{ inputs.code }}",
            "core.info(1); ${{ vars.MORE }}",
            // Where cigen can't tell what's a string.
            "core.info('never closes)",
            "core.info('two\nlines')",
            "/* never closes",
            "core.info(`${ ${{ inputs.code }} }`)",
            "core.info(`${name`)",
            "core.info(`never closes)",
        ] {
            assert!(refused(script).is_some(), "{script}");
        }
    }
}
