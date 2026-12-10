//! Where a file's text moves before it runs something (#556): the directory after `cd`,
//! `pushd`, `-C`, `--directory`, `--prefix`, `--cwd` or `--dir` (`cd sub; sh ../tools/b.sh`,
//! `make -C sub`, `npm --prefix pkg run setup`). A script it then runs finds its relative names
//! and its task runner's files there, so the search adds each to the directories it resolves
//! from (`scan.rs`), all the way down the chain.

/// Words after which the next word is a directory to run in.
const MOVES: &[&str] = &[
    "cd",
    "pushd",
    "-C",
    "--directory",
    "--prefix",
    "--cwd",
    "--dir",
];

/// The directories `text` names to move into, as written (`sub`, `../pkg`). A word with a `$`
/// is left out: its value is unseen, and a script run there by a relative path is refused as
/// a script by an unseen directory.
pub(super) fn moves(text: &str) -> Vec<&str> {
    let words: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || "\"'`;&|<>()[]{}\0\u{feff}\u{fffd}".contains(c))
        .filter(|word| !word.is_empty())
        .collect();
    let mut found = Vec::new();
    for (at, word) in words.iter().enumerate() {
        let value = if MOVES.contains(word) {
            words.get(at + 1).copied()
        } else if let Some((flag, value)) = word.split_once('=')
            && flag.starts_with("--")
            && MOVES.contains(&flag)
        {
            Some(value)
        } else {
            word.strip_prefix("-C").filter(|value| !value.is_empty())
        };
        if let Some(value) = value.filter(|value| !value.contains('$') && !value.starts_with('-')) {
            found.push(value);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::moves;

    #[test]
    fn finds_each_spelling_of_a_move() {
        assert_eq!(
            moves("cd sub; sh ../tools/b.sh && make -C lib --directory=x -Cy"),
            ["sub", "lib", "x", "y"]
        );
        assert_eq!(moves(r#"{"s": "cd pkg && sh ../tools/n.sh"}"#), ["pkg"]);
        assert_eq!(moves("pushd \"$DIR\"; npm --prefix web run a"), ["web"]);
        assert!(moves("cd").is_empty());
    }
}
