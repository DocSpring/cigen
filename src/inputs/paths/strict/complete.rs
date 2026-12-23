//! Whether a script is complete on its own (#604): read in place of the line that sources it,
//! its text must end where bash's `source` ends it, at the top level. A last line that continues
//! (`\`), a quote or here-doc left open, or an `if`, `case`, loop, group or subshell left open
//! would run on into the step's next lines, where under `source` it is a syntax error.

use super::lex::{Kind, tokens};
use crate::inputs::paths::guard::lines_joined;

/// Whether `text` lexes in full and closes every compound command it opens. Anything the
/// grammar's lexer doesn't read (a here-doc, an escape, a quote it can't close) is not complete.
pub(in crate::inputs) fn complete(text: &str) -> bool {
    if text.trim_end().ends_with('\\') {
        return false;
    }
    let Ok(tokens) = tokens(&lines_joined(text), false) else {
        return false;
    };
    // What each open compound command waits for to close.
    let mut open: Vec<&str> = Vec::new();
    // A word here starts a command, where a keyword is one.
    let mut command = true;
    for token in &tokens {
        match &token.kind {
            Kind::Word(word) => {
                let keyword = command && word.literal && !word.only_quoted;
                let text = word.text.as_str();
                let opens = match text {
                    "if" => Some("fi"),
                    "case" => Some("esac"),
                    "for" | "while" | "until" | "select" => Some("done"),
                    _ => None,
                };
                let closes = matches!(text, "fi" | "esac" | "done");
                if keyword && let Some(closer) = opens {
                    open.push(closer);
                } else if keyword && closes && open.pop() != Some(text) {
                    return false;
                }
                // After these keywords a command starts again; after any other word, its
                // arguments follow.
                command = keyword
                    && matches!(
                        text,
                        "then" | "do" | "else" | "elif" | "if" | "while" | "until" | "!"
                    );
            }
            Kind::Op(op) => {
                let closed = match *op {
                    "{" => {
                        open.push("}");
                        true
                    }
                    // In a `case`, a `(` may open a pattern, closed by its `)` as well.
                    "(" => {
                        open.push(")");
                        true
                    }
                    "}" => open.pop() == Some("}"),
                    // A `case` pattern ends with a `)` that nothing opened.
                    ")" if open.last() == Some(&")") => open.pop().is_some(),
                    ")" => open.last() == Some(&"esac"),
                    _ => true,
                };
                if !closed {
                    return false;
                }
                command = true;
            }
            Kind::Newline => command = true,
            Kind::Redirect(_) => {}
        }
    }
    open.is_empty()
}

#[cfg(test)]
mod tests {
    use super::complete;

    #[test]
    fn only_a_script_that_ends_at_the_top_level_is_complete() {
        for text in [
            "export A=1\n",
            "cd sub\n",
            "if [ -d sub ]; then\n  cd sub\nfi\n",
            "for d in a b; do\n  echo $d\ndone\n",
            "case x in\n  a) cd a ;;\n  (b) cd b ;;\nesac\n",
            "f() { echo hi; }\n",
            "( cd sub )\n",
            "echo \\\n  hi\n",
            "echo done fi\n",
        ] {
            assert!(complete(text), "{text:?}");
        }
        for text in [
            "echo hi \\\n",
            "echo hi \\",
            "echo 'open\n",
            "echo \"open\n",
            "cat <<EOF\nhi\n",
            "if true; then\n  cd sub\n",
            "for d in a; do\n",
            "while true; do echo; \n",
            "case x in\n a) ;;\n",
            "f() {\n  echo hi\n",
            "( cd sub\n",
            "fi\n",
            "}\n",
            "if true; then echo fi\n",
        ] {
            assert!(!complete(text), "{text:?}");
        }
    }
}
