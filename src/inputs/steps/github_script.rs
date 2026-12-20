//! `actions/github-script`'s `script` is JavaScript the action's Node runtime runs, never shell
//! (#666), so it isn't read for moves or the paths it names. cigen doesn't parse JavaScript: a
//! script is read only when it holds none of the text that could reach a file, a module, a
//! global, code built from text or an environment file ([`UNSAFE`]), no computed member access,
//! and no expression in code, whose value cigen can't see.

use super::{Starts, Walk};
use anyhow::Result;
use serde_json::{Map, Value};

/// Text that may let a script read or run a file, reach one through Node's module system or
/// globals, run text as code, or write an environment file for later steps. Matched anywhere,
/// comments and strings included, never word by word: JavaScript has more ways in than cigen
/// could list, so a script is read only when none of these is in it (#948's review).
const UNSAFE: &[&str] = &[
    "require",
    "import",
    "process",
    "global",
    "module",
    "Reflect",
    "eval",
    "Function",
    // `x.constructor.constructor('code')` is `Function` without the name.
    "constructor",
    "setTimeout",
    "setInterval",
    "WebAssembly",
    "__",
    "fs",
    "exec",
    "spawn",
    "glob",
    "io.",
    "exportVariable",
    "addPath",
    "exportSecret",
];

/// Words after which a `[` starts an array, not a member access.
const BEFORE_AN_ARRAY: &[&str] = &["return", "of", "in", "await", "yield", "case", "typeof"];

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
    if let Some(found) = UNSAFE.iter().find(|text| script.contains(*text)) {
        return Some(format!(
            "an `actions/github-script` script with `{found}`, which may read or run a file \
             cigen can't see"
        ));
    }
    if let Some(access) = computed_access(script) {
        return Some(format!(
            "an `actions/github-script` script with `{access}`, a member cigen can't name"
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

/// The first computed member access in `script` (`a['b']`, `names[i]`, `f()[x + 1]`) whose
/// key isn't digits: what it reaches cigen can't name. A `[` after a name, `)` or `]`
/// is an access; after anything else (`labels: ['bug']`) it starts an array.
fn computed_access(script: &str) -> Option<&str> {
    let bytes = script.as_bytes();
    for (open, _) in script.match_indices('[') {
        let before = script[..open].trim_end();
        let Some(&last) = before.as_bytes().last() else {
            continue;
        };
        let name_char = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'$';
        if !(name_char(last) || last == b')' || last == b']') {
            continue;
        }
        let word_start = before
            .bytes()
            .rposition(|c| !name_char(c))
            .map_or(0, |at| at + 1);
        if BEFORE_AN_ARRAY.contains(&&before[word_start..]) {
            continue;
        }
        // The `]` that closes it, nested brackets included.
        let mut depth = 0usize;
        let close = (open..bytes.len()).find(|&at| {
            match bytes[at] {
                b'[' => depth += 1,
                b']' => depth -= 1,
                _ => {}
            }
            depth == 0
        });
        let Some(close) = close else {
            return Some(&script[open..]);
        };
        let key = script[open + 1..close].trim();
        // Only a digit key: a name's value may be built from text (`'constr' + 'uctor'`), which
        // the check for unsafe text can't see (#948's review).
        if key.is_empty() || !key.bytes().all(|c| c.is_ascii_digit()) {
            let start = word_start.min(open);
            return Some(&script[start..=close]);
        }
    }
    None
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
            "await github.rest.issues.createComment({ ...context.repo, issue_number: context.issue.number, body: 'hi' })",
            "await github.rest.issues.addLabels({ ...context.repo, labels: ['bug', 'ci'] })",
            "core.info(context.payload.commits[0].message)",
            "return ['a', 'b']",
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
            // #948's review: more ways into a module, code from text, environment files.
            "__original_require__('child_process')",
            "core.info(context.__proto__)",
            "core.info.constructor.constructor('return 1')()",
            "this['req' + 'uire']('child')",
            "globalThis.require('x')",
            "process.mainModule.require('x')",
            "module.constructor._load('x')",
            "process.binding('x')",
            "setTimeout('code', 0)",
            "setInterval('code', 10)",
            "Reflect.get(core, 'x')",
            "await WebAssembly.instantiate(bytes)",
            "core.exportVariable('A', '1')",
            "core.addPath('bin')",
            "core.exportSecret('x')",
            // A member cigen can't name.
            "context.payload.pull_request['head']",
            "core[name + 'x']('a')",
            "f()['x']",
            "a[0]['b']",
            "a [`x`]",
            "const names = ['a']; core.info(names[i])",
            // Names built from text, which no listed word matches whole.
            "const a = 'fil' + 'ter', b = 'constr' + 'uctor'; [][a][b]('return pro' + 'cess.mainModule.req' + 'uire(\"fs\")')()",
            "const a = 'fil' + 'ter', b = 'constr' + 'uctor'; [][a][b]('return 1')()",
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
