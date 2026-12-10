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

/// The text of each command substitution `word` holds at its top level: `$( … )`, not
/// arithmetic `$(( … ))`, and `` ` … ` ``.
fn inner(word: &str) -> Vec<String> {
    let chars: Vec<char> = word.chars().collect();
    let mut found = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '$'
            && chars.get(index + 1) == Some(&'(')
            && chars.get(index + 2) != Some(&'(')
        {
            let start = index + 2;
            let mut depth = 1;
            let mut end = start;
            while end < chars.len() && depth > 0 {
                match chars[end] {
                    '(' => depth += 1,
                    ')' => depth -= 1,
                    _ => {}
                }
                end += 1;
            }
            // An unclosed one runs to the end of the word.
            let close = if depth == 0 { end - 1 } else { end };
            found.push(chars[start..close].iter().collect());
            index = end;
        } else if chars[index] == '`' {
            let start = index + 1;
            let end = (start..chars.len())
                .find(|&at| chars[at] == '`')
                .unwrap_or(chars.len());
            found.push(chars[start..end].iter().collect());
            index = end + 1;
        } else {
            index += 1;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::inner;

    #[test]
    fn each_substitution_at_the_top_is_found() {
        assert_eq!(inner("CID=$(docker run -d img)"), ["docker run -d img"]);
        assert_eq!(inner("a$(b $(c))d`e`"), ["b $(c)", "e"]);
        assert_eq!(inner("$((1 + 2))"), Vec::<String>::new());
        assert_eq!(inner("plain"), Vec::<String>::new());
    }
}
