//! The commands inside a script's command substitutions (`CID=$(docker run -d …)`,
//! `` IMG=`docker build -q ci` ``), which the shell runs as surely as the script's own: the shell
//! words (`shell_tokens`) hold each `$( )` and backtick whole, so the Docker readers would see
//! one word and no command in it.

use super::super::Walk;
use crate::inputs::paths::shell_tokens;

impl Walk<'_> {
    /// `tokens`, then the words of every command substitution in them (nested ones too), each
    /// rooted as the script's words are and set apart by `;`.
    pub(in crate::inputs::steps) fn with_substitutions(&self, tokens: &[String]) -> Vec<String> {
        let mut all = tokens.to_vec();
        let mut pending: Vec<String> = tokens.iter().flat_map(|token| inner(token)).collect();
        while let Some(text) = pending.pop() {
            let words: Vec<String> = shell_tokens(&text, false)
                .iter()
                .map(|word| self.rules.rooted(word))
                .collect();
            pending.extend(words.iter().flat_map(|word| inner(word)));
            all.push(";".to_string());
            all.extend(words);
        }
        all
    }
}

/// The text of each command substitution `word` holds at its top level: `$( … )` and
/// `` ` … ` ``. Quotes and backslashes inside one are read as the shell reads them, so a `)` in
/// quotes doesn't end it. `$(( … ))` is arithmetic, or a substitution of a subshell when the shell
/// can't read it as arithmetic (`$((cd ci && docker run …))`): its text is read as commands
/// either way, which finds no Docker command in a sum.
fn inner(word: &str) -> Vec<String> {
    let chars: Vec<char> = word.chars().collect();
    let mut found = Vec::new();
    let mut at = 0;
    let mut quoted = false;
    while at < chars.len() {
        match chars[at] {
            '\\' => at += 2,
            '\'' if !quoted => {
                at = skip_single(&chars, at + 1);
            }
            '"' => {
                quoted = !quoted;
                at += 1;
            }
            '$' if chars.get(at + 1) == Some(&'(') => {
                let end = close_paren(&chars, at + 2);
                let text: String = chars[at + 2..end.min(chars.len())].iter().collect();
                found.push(strip_subshell(&text));
                at = end + 1;
            }
            '`' => {
                let (text, end) = backticks(&chars, at + 1);
                found.push(text);
                at = end + 1;
            }
            _ => at += 1,
        }
    }
    found
}

/// Past a single-quoted string that starts at `at`: just after its closing quote.
fn skip_single(chars: &[char], at: usize) -> usize {
    (at..chars.len())
        .find(|&end| chars[end] == '\'')
        .map_or(chars.len(), |end| end + 1)
}

/// Where the `)` that closes a `$(` whose text starts at `at` is (the word's end when it's
/// unclosed), reading quotes, backslashes, nested substitutions and backticks on the way.
fn close_paren(chars: &[char], mut at: usize) -> usize {
    let mut depth = 1;
    let mut quoted = false;
    while at < chars.len() {
        match chars[at] {
            '\\' => at += 1,
            '\'' if !quoted => at = skip_single(chars, at + 1) - 1,
            '"' => quoted = !quoted,
            '`' => at = backticks(chars, at + 1).1,
            '$' if chars.get(at + 1) == Some(&'(') => {
                at = close_paren(chars, at + 2);
            }
            '(' if !quoted => depth += 1,
            ')' if !quoted => {
                depth -= 1;
                if depth == 0 {
                    return at;
                }
            }
            _ => {}
        }
        at += 1;
    }
    chars.len()
}

/// The commands of a backtick substitution whose text starts at `at`, with its escapes undone
/// (`` \` `` is a nested one, `\\` a backslash, `\$` a dollar), and where its closing backtick is.
fn backticks(chars: &[char], mut at: usize) -> (String, usize) {
    let mut text = String::new();
    while at < chars.len() {
        match chars[at] {
            '\\' if matches!(chars.get(at + 1), Some('`' | '\\' | '$')) => {
                text.push(chars[at + 1]);
                at += 2;
                continue;
            }
            '`' => return (text, at),
            c => text.push(c),
        }
        at += 1;
    }
    (text, chars.len())
}

/// `(commands)`, the text of a `$((commands))`, as its commands.
fn strip_subshell(text: &str) -> String {
    text.strip_prefix('(')
        .and_then(|rest| rest.strip_suffix(')'))
        .unwrap_or(text)
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::inner;

    #[test]
    fn each_substitution_at_the_top_is_found() {
        assert_eq!(inner("CID=$(docker run -d img)"), ["docker run -d img"]);
        assert_eq!(inner("a$(b $(c))d`e`"), ["b $(c)", "e"]);
        assert_eq!(inner("plain"), Vec::<String>::new());
    }

    #[test]
    fn a_parenthesis_in_quotes_doesnt_end_one() {
        assert_eq!(
            inner("X=$(echo ')' ; docker run -v ./ci:/w img)"),
            ["echo ')' ; docker run -v ./ci:/w img"]
        );
        assert_eq!(inner(r#"$(echo ")" \) x)"#), [r#"echo ")" \) x"#]);
        assert_eq!(inner("$(echo '(' ; y)"), ["echo '(' ; y"]);
        // A `$(` in single quotes is text.
        assert_eq!(inner("'$(x)'"), Vec::<String>::new());
    }

    #[test]
    fn escaped_backticks_nest() {
        assert_eq!(inner(r"`a \`b\` c`"), ["a `b` c"]);
        assert_eq!(inner(r"`a \`b\``").len(), 1);
    }

    #[test]
    fn a_subshell_in_dollar_double_parentheses_is_read() {
        assert_eq!(
            inner("$((cd ci && docker run x))"),
            ["cd ci && docker run x"]
        );
        assert_eq!(inner("$((1 + 2))"), ["1 + 2"]);
    }
}
