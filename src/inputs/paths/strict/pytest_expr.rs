//! pytest's `-m` and `-k` take a marker or keyword expression, never a path, so a variable
//! there names no script (#870): `pytest -m "not slow$EXTRA"`. Only strict spellings count, each
//! of which leaves the value nothing but the expression:
//!
//! - the value is in double quotes, so bash doesn't split it into more arguments (`-m $X` could
//!   carry `-p plugin` or a path);
//! - each expansion in it is a plain variable (`$NAME`, `${NAME}`), never a command's output, an
//!   operator (`${X:-…}`) or a `${{ … }}` GitHub writes into the script;
//! - `-m`/`-k` is a word of its own or glued to the value (`-m"…"`), never in a cluster (`-vm`);
//! - the word before `-m`/`-k` doesn't start an option that would take it as a value (`-p -m`);
//! - no `--` comes before it, after which every word is a path;
//! - pytest is run as `pytest`, `py.test`, `python -m pytest` or `uv run pytest`, spelled exactly.

use super::lex::Word;

/// pytest's options that take no value, which may stand before `-m` or `-k`. Any other option
/// there may take `-m` as its value, leaving the expression as a path.
const SWITCHES: &[&str] = &[
    "-x",
    "-q",
    "-qq",
    "-v",
    "-vv",
    "-vvv",
    "-s",
    "-l",
    "--exitfirst",
    "--quiet",
    "--verbose",
    "--strict-markers",
    "--lf",
    "--ff",
    "--sw",
    "--last-failed",
    "--failed-first",
    "--stepwise",
    "--no-header",
    "--showlocals",
];

/// Whether `args[index]` is the expression of pytest's `-m` or `-k` in the command `name`.
pub(super) fn expression(name: &str, args: &[Word], index: usize) -> bool {
    let Some(start) = pytest_args(name, args) else {
        return false;
    };
    if index < start || !only_variables(&args[index]) {
        return false;
    }
    if args[start..index]
        .iter()
        .any(|word| word.text == "--" || !word.literal)
    {
        return false;
    }
    let word = &args[index];
    // Glued: `-m"not slow$X"`, with the option's letters outside any expansion.
    let glued = ["-m", "-k"]
        .iter()
        .any(|option| word.text.starts_with(option) && word.text.len() > 2)
        && word.expansions.iter().all(|range| range.start >= 2);
    let option_at = if glued {
        index
    } else if index > start && matches!(args[index - 1].text.as_str(), "-m" | "-k") {
        index - 1
    } else {
        return false;
    };
    option_at == start || {
        let before = args[option_at - 1].text.as_str();
        !before.starts_with('-')
            || (before.starts_with("--") && before.contains('='))
            || SWITCHES.contains(&before)
    }
}

/// Where pytest's own arguments start in `args`, when `name` with `args` runs pytest.
fn pytest_args(name: &str, args: &[Word]) -> Option<usize> {
    let text = |at: usize| args.get(at).map(|word| word.text.as_str());
    let python = name
        .strip_prefix("python")
        .is_some_and(|version| version.chars().all(|c| c.is_ascii_digit() || c == '.'));
    match name {
        "pytest" | "py.test" => Some(0),
        "uv" if text(0) == Some("run") && text(1) == Some("pytest") => Some(2),
        _ if python && text(0) == Some("-m") && text(1) == Some("pytest") => Some(2),
        _ => None,
    }
}

/// Whether every expansion in `word` is a plain variable inside double quotes, and nothing
/// else in it is read: no glob, brace or split.
fn only_variables(word: &Word) -> bool {
    !word.expansions.is_empty()
        && !word.split
        && !word.glob
        && !word.braced
        && word.quoted.iter().all(|quoted| *quoted)
        && word
            .expansions
            .iter()
            .all(|range| plain_variable(&word.text[range.clone()]))
}

/// `$NAME` or `${NAME}`, and never the stand-in for a `${{ … }}` cigen can't read
/// (`${CIGEN_TEMPLATE}`): GitHub writes that one's text into the script before bash runs, where
/// a `"` in it would close the quotes.
fn plain_variable(text: &str) -> bool {
    let name = match text.strip_prefix("${") {
        Some(rest) => rest.strip_suffix('}'),
        None => text.strip_prefix('$'),
    };
    name.is_some_and(|name| {
        name != "CIGEN_TEMPLATE"
            && name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}
