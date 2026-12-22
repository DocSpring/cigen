//! The names an `actions/github-script` script can reach (#948's review). JavaScript has more ways
//! to a file than any list of words, so what a script may name is an allowlist: every identifier
//! that isn't a member (`a.b`'s `b`) or a key (`{ b: 1 }`) must be a keyword, a name the script
//! declares, or one of [`GLOBALS`]. A computed member or key (`a[b]`, `{ [b]: c }`) may only be a
//! digit (`a[0]`), since its name may be built from text.
//!
//! cigen doesn't track scopes: a name the script declares anywhere counts everywhere. So a script
//! may not declare a name that's one of Node's or the action's own globals (`const Object = 1`
//! in a block, then `Object` outside it, would reach the real one).

/// The keywords and literals a script may use.
const KEYWORDS: &[&str] = &[
    "async",
    "await",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "default",
    "delete",
    "do",
    "else",
    "extends",
    "false",
    "finally",
    "for",
    "function",
    "if",
    "in",
    "instanceof",
    "let",
    "new",
    "null",
    "of",
    "return",
    "switch",
    "throw",
    "true",
    "try",
    "typeof",
    "undefined",
    "var",
    "void",
    "while",
    "yield",
    "NaN",
    "Infinity",
];

/// The globals a script may name. `Object`, `Reflect`, `Proxy`, `Symbol`, `globalThis`, `this`
/// and `fetch` are left out on purpose: each reaches `Function` or the network.
pub(super) const GLOBALS: &[&str] = &[
    "github",
    "context",
    "core",
    "JSON",
    "Math",
    "String",
    "Number",
    "Boolean",
    "Array",
    "Date",
    "console",
    "Promise",
    "Set",
    "Map",
    "parseInt",
    "parseFloat",
    "encodeURIComponent",
    "decodeURIComponent",
    "isNaN",
];

/// Node 24's globals and built-in modules (`Object.getOwnPropertyNames(globalThis)` under
/// `node -e`), and the names `actions/github-script` passes a script: none may be declared.
const RUNTIME_NAMES: &[&str] = &[
    "AbortController",
    "AbortSignal",
    "AggregateError",
    "Array",
    "ArrayBuffer",
    "AsyncDisposableStack",
    "Atomics",
    "BigInt",
    "BigInt64Array",
    "BigUint64Array",
    "Blob",
    "Boolean",
    "BroadcastChannel",
    "Buffer",
    "ByteLengthQueuingStrategy",
    "CloseEvent",
    "CompressionStream",
    "CountQueuingStrategy",
    "Crypto",
    "CryptoKey",
    "CustomEvent",
    "DOMException",
    "DataView",
    "Date",
    "DecompressionStream",
    "DisposableStack",
    "Error",
    "EvalError",
    "Event",
    "EventTarget",
    "File",
    "FinalizationRegistry",
    "Float16Array",
    "Float32Array",
    "Float64Array",
    "FormData",
    "Function",
    "Headers",
    "Infinity",
    "Int16Array",
    "Int32Array",
    "Int8Array",
    "Intl",
    "Iterator",
    "JSON",
    "Map",
    "Math",
    "MessageChannel",
    "MessageEvent",
    "MessagePort",
    "NaN",
    "Navigator",
    "Number",
    "Object",
    "Performance",
    "PerformanceEntry",
    "PerformanceMark",
    "PerformanceMeasure",
    "PerformanceObserver",
    "PerformanceObserverEntryList",
    "PerformanceResourceTiming",
    "Promise",
    "Proxy",
    "RangeError",
    "ReadableByteStreamController",
    "ReadableStream",
    "ReadableStreamBYOBReader",
    "ReadableStreamBYOBRequest",
    "ReadableStreamDefaultController",
    "ReadableStreamDefaultReader",
    "ReferenceError",
    "Reflect",
    "RegExp",
    "Request",
    "Response",
    "Set",
    "SharedArrayBuffer",
    "String",
    "SubtleCrypto",
    "SuppressedError",
    "Symbol",
    "SyntaxError",
    "TextDecoder",
    "TextDecoderStream",
    "TextEncoder",
    "TextEncoderStream",
    "TransformStream",
    "TransformStreamDefaultController",
    "TypeError",
    "URIError",
    "URL",
    "URLPattern",
    "URLSearchParams",
    "Uint16Array",
    "Uint32Array",
    "Uint8Array",
    "Uint8ClampedArray",
    "WeakMap",
    "WeakRef",
    "WeakSet",
    "WebAssembly",
    "WebSocket",
    "WritableStream",
    "WritableStreamDefaultController",
    "WritableStreamDefaultWriter",
    "__dirname",
    "__filename",
    "assert",
    "async_hooks",
    "atob",
    "btoa",
    "buffer",
    "child_process",
    "clearImmediate",
    "clearInterval",
    "clearTimeout",
    "cluster",
    "console",
    "constants",
    "crypto",
    "decodeURI",
    "decodeURIComponent",
    "dgram",
    "diagnostics_channel",
    "dns",
    "domain",
    "encodeURI",
    "encodeURIComponent",
    "escape",
    "eval",
    "events",
    "exports",
    "fetch",
    "fs",
    "global",
    "globalThis",
    "http",
    "http2",
    "https",
    "inspector",
    "isFinite",
    "isNaN",
    "module",
    "navigator",
    "net",
    "os",
    "parseFloat",
    "parseInt",
    "path",
    "perf_hooks",
    "performance",
    "process",
    "punycode",
    "querystring",
    "queueMicrotask",
    "readline",
    "repl",
    "require",
    "setImmediate",
    "setInterval",
    "setTimeout",
    "stream",
    "string_decoder",
    "structuredClone",
    "sys",
    "timers",
    "tls",
    "trace_events",
    "tty",
    "undefined",
    "unescape",
    "url",
    "util",
    "v8",
    "vm",
    "wasi",
    "worker_threads",
    "zlib",
    // What `actions/github-script` passes the script.
    "github",
    "context",
    "core",
    "glob",
    "io",
    "exec",
    "octokit",
    "getOctokit",
    "__original_require__",
    "arguments",
    "this",
];

/// Words after which a `[` starts an array and a `/` a regular expression.
const BEFORE_A_VALUE: &[&str] = &[
    "const",
    "let",
    "var",
    "return",
    "of",
    "in",
    "await",
    "yield",
    "case",
    "typeof",
    "delete",
    "void",
    "new",
    "throw",
    "else",
    "do",
    "instanceof",
];

/// A piece of a script's code.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Token<'a> {
    Name(&'a str),
    Number(&'a str),
    /// A string, a template literal's text or a regular expression: data.
    Text,
    /// Punctuation: `...`, `?.` and `=>` as one, any other character alone.
    Mark(&'a str),
}

/// Why `script`'s names aren't all ones it may reach, if they aren't.
pub(super) fn refused(script: &str) -> Option<String> {
    let tokens = match tokens(script) {
        Ok(tokens) => tokens,
        Err(why) => return Some(why.to_string()),
    };
    if let Some(key) = computed(&tokens) {
        return Some(key);
    }
    let declared = declared(&tokens);
    if let Some(name) = declared.iter().find(|name| RUNTIME_NAMES.contains(name)) {
        return Some(format!(
            "`{name}` declared, which hides a global cigen can't see past"
        ));
    }
    for (at, token) in tokens.iter().enumerate() {
        let Token::Name(name) = token else { continue };
        let before = at.checked_sub(1).map(|at| &tokens[at]);
        let after = tokens.get(at + 1);
        // A member (`a.b`, `a?.b`) or a key (`{ b: 1 }`, `{ b() {} }` is a name the check reads).
        if matches!(before, Some(Token::Mark("." | "?."))) {
            continue;
        }
        if matches!(before, Some(Token::Mark("{" | ","))) && after == Some(&Token::Mark(":")) {
            continue;
        }
        if KEYWORDS.contains(name) || GLOBALS.contains(name) || declared.contains(name) {
            continue;
        }
        return Some(format!("`{name}`, a name cigen can't tell is safe"));
    }
    None
}

/// The first computed member or key in `tokens` whose key isn't a digit.
fn computed(tokens: &[Token]) -> Option<String> {
    // The brackets open at each point, innermost last.
    let mut open: Vec<&str> = Vec::new();
    for (at, token) in tokens.iter().enumerate() {
        let Token::Mark(mark) = token else { continue };
        match *mark {
            "(" | "{" => open.push(mark),
            ")" | "}" | "]" => {
                open.pop();
            }
            "[" => {
                let before = at.checked_sub(1).map(|at| &tokens[at]);
                let member = match before {
                    Some(Token::Name(name)) => !BEFORE_A_VALUE.contains(name),
                    Some(Token::Number(_) | Token::Text) => true,
                    Some(Token::Mark(mark)) => matches!(*mark, ")" | "]" | "?."),
                    None => false,
                };
                let key_in_braces =
                    matches!(before, Some(Token::Mark("{" | ","))) && open.last() == Some(&"{");
                let close = closing(tokens, at);
                let before_colon = close
                    .and_then(|close| tokens.get(close + 1))
                    .is_some_and(|after| *after == Token::Mark(":"));
                open.push("[");
                if !(member || key_in_braces || before_colon) {
                    continue;
                }
                let digit = close.is_some_and(|close| {
                    close == at + 2
                        && matches!(&tokens[at + 1], Token::Number(n) if n.bytes().all(|c| c.is_ascii_digit()))
                });
                if !digit {
                    return Some("a computed member or key, whose name cigen can't see".into());
                }
            }
            _ => {}
        }
    }
    None
}

/// The index of the `]` that closes the `[` at `at`.
fn closing(tokens: &[Token], at: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (index, token) in tokens.iter().enumerate().skip(at) {
        match token {
            Token::Mark("[" | "(" | "{") => depth += 1,
            Token::Mark("]" | ")" | "}") => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(index);
                }
            }
            _ => {}
        }
    }
    None
}

/// The names `tokens` declare: after `const`, `let` or `var` (patterns too), `function` and
/// `class`, a function's or an arrow's parameters, and `catch (e)`. A name counts in a binding
/// place: after `{ , [ ( : ...` and before `, } ] ) =`, so a default value's names (`{ a = b }`)
/// stay references.
fn declared<'a>(tokens: &[Token<'a>]) -> Vec<&'a str> {
    let mut names: Vec<&'a str> = Vec::new();
    let binding = |range: std::ops::Range<usize>, names: &mut Vec<&'a str>| {
        for at in range {
            let Token::Name(name) = tokens[at] else {
                continue;
            };
            let before = at.checked_sub(1).map(|at| &tokens[at]);
            let after = tokens.get(at + 1);
            if matches!(
                before,
                Some(Token::Mark("{" | "," | "[" | "(" | ":" | "..."))
            ) && matches!(after, Some(Token::Mark("," | "}" | "]" | ")" | "=")))
            {
                names.push(name);
            }
        }
    };
    for (at, token) in tokens.iter().enumerate() {
        match token {
            Token::Name("const" | "let" | "var") => match tokens.get(at + 1) {
                Some(Token::Name(name)) => names.push(*name),
                Some(Token::Mark("{" | "[")) => {
                    if let Some(end) = closing(tokens, at + 1) {
                        binding(at + 1..end + 1, &mut names);
                    }
                }
                _ => {}
            },
            Token::Name("function" | "class") => {
                let mut next = at + 1;
                if let Some(Token::Name(name)) = tokens.get(next) {
                    names.push(*name);
                    next += 1;
                }
                if tokens.get(next) == Some(&Token::Mark("("))
                    && let Some(end) = closing(tokens, next)
                {
                    binding(next..end + 1, &mut names);
                }
            }
            Token::Name("catch") if tokens.get(at + 1) == Some(&Token::Mark("(")) => {
                if let Some(end) = closing(tokens, at + 1) {
                    binding(at + 1..end + 1, &mut names);
                }
            }
            Token::Mark("=>") => match at.checked_sub(1).map(|at| &tokens[at]) {
                Some(Token::Name(name)) => names.push(*name),
                Some(Token::Mark(")")) => {
                    if let Some(start) = opening(tokens, at - 1) {
                        binding(start..at, &mut names);
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }
    // More declarators in one statement: `const a = 1, b = 2`. A `,` at the statement's own
    // depth starts the next.
    let mut more = Vec::new();
    for (at, token) in tokens.iter().enumerate() {
        if !matches!(token, Token::Name("const" | "let" | "var")) {
            continue;
        }
        let mut depth = 0usize;
        for index in at + 1..tokens.len() {
            match &tokens[index] {
                Token::Mark("(" | "[" | "{") => depth += 1,
                Token::Mark(")" | "]" | "}") if depth == 0 => break,
                Token::Mark(")" | "]" | "}") => depth -= 1,
                Token::Mark(";") if depth == 0 => break,
                Token::Name("of" | "in") if depth == 0 => break,
                Token::Mark(",") if depth == 0 => match tokens.get(index + 1) {
                    Some(Token::Name(name)) => more.push(*name),
                    Some(Token::Mark("{" | "[")) => {
                        if let Some(end) = closing(tokens, index + 1) {
                            binding(index + 1..end + 1, &mut more);
                        }
                    }
                    _ => {}
                },
                _ => {}
            }
        }
    }
    names.extend(more);
    names
}

/// The index of the `(` that the `)` at `at` closes.
fn opening(tokens: &[Token], at: usize) -> Option<usize> {
    let mut depth = 0usize;
    for index in (0..=at).rev() {
        match tokens[index] {
            Token::Mark("]" | ")" | "}") => depth += 1,
            Token::Mark("[" | "(" | "{") => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(index);
                }
            }
            _ => {}
        }
    }
    None
}

/// `script` as tokens, with strings, comments, template text and regular expressions read past,
/// and a template's `${ … }` read as code.
fn tokens(script: &str) -> Result<Vec<Token<'_>>, &'static str> {
    let mut out = Vec::new();
    let end = code(script, 0, false, &mut out)?;
    debug_assert_eq!(end, script.len());
    Ok(out)
}

fn name_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'$'
}

/// Reads code from `index` into `out`: to the end, or, `nested` in a template's `${`, to just
/// past its `}`.
fn code<'a>(
    script: &'a str,
    mut index: usize,
    nested: bool,
    out: &mut Vec<Token<'a>>,
) -> Result<usize, &'static str> {
    let bytes = script.as_bytes();
    let mut depth = 0usize;
    while index < bytes.len() {
        let c = bytes[index];
        let rest = &script[index..];
        if c.is_ascii_whitespace() {
            index += 1;
        } else if rest.starts_with("//") {
            index += rest.find('\n').unwrap_or(rest.len());
        } else if let Some(comment) = rest.strip_prefix("/*") {
            index += 2 + comment.find("*/").ok_or("a comment that never closes")? + 2;
        } else if c == b'\'' || c == b'"' {
            index += 1;
            loop {
                match bytes.get(index) {
                    None | Some(b'\n') => return Err("a string that never closes"),
                    Some(b'\\') => index += 2,
                    Some(&q) if q == c => break,
                    Some(_) => index += 1,
                }
            }
            index += 1;
            out.push(Token::Text);
        } else if c == b'`' {
            index = template(script, index + 1, out)?;
        } else if c == b'/' && starts_a_value(out) {
            index = regex(bytes, index + 1)?;
            out.push(Token::Text);
        } else if c.is_ascii_digit()
            || (c == b'.' && bytes.get(index + 1).is_some_and(u8::is_ascii_digit))
        {
            let start = index;
            while index < bytes.len() && (name_char(bytes[index]) || bytes[index] == b'.') {
                index += 1;
            }
            out.push(Token::Number(&script[start..index]));
        } else if name_char(c) || c >= 0x80 {
            // Any other character in a name (`\u` escapes, letters past ASCII) refuses the
            // script: a name cigen reads must be the name JavaScript reads.
            if c >= 0x80 {
                return Err("a character past ASCII in code");
            }
            let start = index;
            while index < bytes.len() && name_char(bytes[index]) {
                index += 1;
            }
            out.push(Token::Name(&script[start..index]));
        } else if c == b'\\' {
            return Err("a backslash in code");
        } else {
            let mark = ["...", "?.", "=>"]
                .into_iter()
                .find(|mark| {
                    rest.starts_with(mark)
                        && !(*mark == "?." && rest[2..].starts_with(|c: char| c.is_ascii_digit()))
                })
                .unwrap_or(&rest[..1]);
            match mark {
                "{" => depth += 1,
                "}" if nested && depth == 0 => return Ok(index + 1),
                "}" => depth = depth.saturating_sub(1),
                _ => {}
            }
            out.push(Token::Mark(mark));
            index += mark.len();
        }
    }
    if nested {
        return Err("a template literal's `${` that never closes");
    }
    Ok(index)
}

/// Whether a `/` after `out` starts a regular expression: after nothing, an operator or an
/// opening bracket, or a word such as `return`. After a name, a number, a string or a closing
/// bracket it divides; where JavaScript could read either (after `}`), it's read as division,
/// so what follows is checked as code.
fn starts_a_value(out: &[Token]) -> bool {
    match out.last() {
        None => true,
        Some(Token::Name(name)) => BEFORE_A_VALUE.contains(name),
        Some(Token::Number(_) | Token::Text) => false,
        Some(Token::Mark(mark)) => !matches!(*mark, ")" | "]" | "}"),
    }
}

/// Reads a regular expression from `index`, just after its `/`, to just past its flags.
fn regex(bytes: &[u8], mut index: usize) -> Result<usize, &'static str> {
    let mut class = false;
    loop {
        match bytes.get(index) {
            None | Some(b'\n') => return Err("a regular expression that never closes"),
            Some(b'\\') => index += 2,
            Some(b'[') => {
                class = true;
                index += 1;
            }
            Some(b']') => {
                class = false;
                index += 1;
            }
            Some(b'/') if !class => break,
            Some(_) => index += 1,
        }
    }
    index += 1;
    while bytes.get(index).copied().is_some_and(name_char) {
        index += 1;
    }
    Ok(index)
}

/// Reads a template literal from `index`, just after its backtick, to just past the closing one.
fn template<'a>(
    script: &'a str,
    mut index: usize,
    out: &mut Vec<Token<'a>>,
) -> Result<usize, &'static str> {
    let bytes = script.as_bytes();
    out.push(Token::Text);
    loop {
        match bytes.get(index) {
            None => return Err("a template literal that never closes"),
            Some(b'\\') => index += 2,
            Some(b'`') => return Ok(index + 1),
            // GitHub's expression is pasted in before Node runs: `code_expression` reads it.
            Some(b'$') if script[index..].starts_with("${{") => index += 3,
            Some(b'$') if script[index..].starts_with("${") => {
                out.push(Token::Mark("("));
                index = code(script, index + 2, true, out)?;
                out.push(Token::Mark(")"));
            }
            Some(_) => index += 1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::refused;

    #[test]
    fn names_a_script_may_reach_are_read() {
        for script in [
            "// Don't comment twice.\ngithub.rest.issues.createComment({ ...context.repo, issue_number: 1, body: 'hi' })",
            "await github.rest.issues.createComment({ ...context.repo, issue_number: context.issue.number, body: 'hi' })",
            "const labels = context.payload.pull_request.labels;\nfor (const label of labels) { core.info(label.name) }",
            "const labels = context.payload.labels;\nconst names = labels.map(l => l.name)",
            "const names = context.payload.labels.map((l, i) => `${i}: ${l.name}`)",
            "try { await run() } catch (e) { core.setFailed(e.message) }\nasync function run() {}",
            "const { data: pulls } = await github.rest.pulls.list({ ...context.repo });\ncore.info(pulls.length)",
            "const [first, second] = [1, 2]; core.info(first + second)",
            "const a = 1, b = 2; core.info(a + b)",
            "core.info(context.payload.commits[0].message)",
            "await github.rest.issues.addLabels({ ...context.repo, labels: ['bug', 'ci'] })",
            "core.info('a [link](x)')",
            "const text = 'x'.replace(/\\s+/g, ' ')",
            "core.info(Math.max(1, 2) / 2)",
            "core.setOutput('n', `${context.runNumber}`)",
            "if (!context.payload.pull_request) { return }",
            "const sha = context.sha?.slice(0, 7)",
        ] {
            assert_eq!(refused(script), None, "{script}");
        }
    }

    #[test]
    fn names_a_script_may_not_reach_are_refused() {
        for script in [
            // Routes to `Function` with no listed word (#948's review).
            "Object.values(Object.getOwnPropertyDescriptors(Object.getPrototypeOf(() => 1))).find(d => d.value && d.value.name === 'Func' + 'tion').value",
            "const b = 'constr' + 'uctor'; const { [b]: F } = () => 1;",
            "Object.keys(x)",
            "core.info(Symbol.iterator)",
            "core.info(this)",
            "core.info(arguments)",
            "core.info(globalThis)",
            "core.info(Proxy)",
            "await fetch('https://example.com')",
            "core.info(Buffer.from('x'))",
            "core.info(unknownName)",
            // A declared name that hides a global, used outside its block.
            "{ const Object = 1 } Object.getPrototypeOf(f)",
            "const Reflect = 1",
            // Computed keys in objects and patterns.
            "const o = { [b]: 1 }",
            "const o = { a: 1, [b]: 2 }",
            "const { ['x']: y } = context",
            // A member reached with a computed name.
            "context['payload']",
            "'abc'[b]",
            // What the tokens can't tell.
            "core.info(\\u0061)",
            "core.info(ä)",
        ] {
            assert!(refused(script).is_some(), "{script}");
        }
    }
}
