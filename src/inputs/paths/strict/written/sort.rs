//! The files `sort` writes itself.

use super::super::lex::Word;

/// The files `sort`'s output options name: `-o FILE`, `-oFILE`, a cluster ending in `o`, and
/// `--output` or any abbreviation of it, with `=FILE` or before FILE.
pub(super) fn sort_outputs(args: &[Word]) -> Vec<(&Word, &str)> {
    let mut outputs = Vec::new();
    for (index, word) in args.iter().enumerate() {
        let text = word.text.as_str();
        let next = || args.get(index + 1).map(|word| (word, word.text.as_str()));
        let joined = if text.starts_with("--o") {
            text.split_once('=').map(|(_, file)| file)
        } else if text.starts_with('-') && !text.starts_with("--") {
            let Some((_, file)) = text.split_once('o') else {
                continue;
            };
            Some(file).filter(|file| !file.is_empty())
        } else {
            continue;
        };
        outputs.extend(joined.map(|file| (word, file)).or_else(next));
    }
    outputs
}
