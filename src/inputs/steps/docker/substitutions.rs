//! The commands inside a script's command substitutions (`CID=$(docker run -d …)`,
//! `` IMG=`docker build -q ci` ``), which the shell runs as surely as the script's own: the shell
//! words (`shell_tokens`) hold each `$( )` and backtick whole, so the Docker readers would see
//! one word and no command in it.

use super::super::Walk;
use crate::inputs::paths::{group_end, shell_tokens};

impl Walk<'_> {
    /// `tokens`, then the words of every command substitution in them (nested ones too), each
    /// rooted as the script's words are and set apart by `;`.
    pub(in crate::inputs::steps) fn with_substitutions(&self, tokens: &[String]) -> Vec<String> {
        let mut all = tokens.to_vec();
        let mut pending: Vec<String> = tokens.iter().flat_map(|token| inner(token)).collect();
        pending.extend(shell_commands(tokens));
        while let Some(text) = pending.pop() {
            let words: Vec<String> = shell_tokens(&text, false)
                .iter()
                .map(|word| self.rules.rooted(word))
                .collect();
            pending.extend(words.iter().flat_map(|word| inner(word)));
            pending.extend(shell_commands(&words));
            all.push(";".to_string());
            all.extend(words);
        }
        all
    }
}

/// The command text a shell is given with `-c` (`sh -c "docker run …"`, `bash -ec '…'`), which it
/// runs as surely as the script's own.
fn shell_commands(tokens: &[String]) -> Vec<String> {
    let mut found = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        let program = token.rsplit('/').next().unwrap_or(token);
        if !matches!(program, "sh" | "bash" | "dash" | "zsh" | "ksh" | "ash") {
            continue;
        }
        let mut at = index + 1;
        while let Some(flag) = tokens.get(at).filter(|flag| flag.starts_with('-')) {
            at += 1;
            // `-c`, or a cluster with `c` in it (`-ec`, `-lc`): the next word is the command.
            if !flag.starts_with("--") && flag.contains('c') {
                if let Some(command) = tokens.get(at) {
                    found.push(command.clone());
                }
                break;
            }
        }
    }
    found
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
    // The word's own quotes are gone (`shell_tokens` removed them), so a quote or backslash at
    // its top level is text: `"it's $(docker run …)"` arrives as `it's $(docker run …)`. Inside a
    // substitution the text is raw, quotes and all, and read as the shell reads it.
    while at < chars.len() {
        match chars[at] {
            '$' if chars.get(at + 1) == Some(&'(') => {
                let end = group_end(&chars, at + 2, '(', ')').unwrap_or(chars.len() + 1);
                let text: String = chars[at + 2..(end - 1).min(chars.len())].iter().collect();
                found.push(strip_subshell(&text));
                at = end;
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
        // An apostrophe in the word's text (its double quotes gone) doesn't hide what follows.
        assert_eq!(inner("it's $(docker run x)"), ["docker run x"]);
        // A comment's `)` and quote are text; a `${ }` holds its own `)`.
        assert_eq!(
            inner("$(echo hi # it's )\ndocker run x)"),
            ["echo hi # it's )\ndocker run x"]
        );
        assert_eq!(
            inner("$(echo ${Y:-)} ; docker run x)"),
            ["echo ${Y:-)} ; docker run x"]
        );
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
