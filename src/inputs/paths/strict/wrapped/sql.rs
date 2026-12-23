//! Database clients (`psql`, `mysql`, `sqlite3`), read positively. Their `-c` and `-e` take SQL
//! and their own commands, and both can run a program or write a file: psql's backslash commands
//! (`\!`, `\o |cmd`), mysql's `system`, `pager` and `tee`, sqlite3's dot-commands (which it
//! takes abbreviated: `.sh`), `COPY … PROGRAM`, a file written by the server (`INTO OUTFILE`,
//! `COPY … TO`), sqlite3's `edit()` and `writefile()`, and a file of commands (`-f`, `.read`,
//! `source`). So only the options below may stand, each spelled in full, and the SQL may hold
//! none of those words. A `$NAME` in the SQL whose value the step's literal `env:` gives
//! (`Rules::sql_env`, #980) is read with that value in, so the check sees the SQL that runs.

use super::Refusal;
use super::Word;
use crate::inputs::paths::strict::why::Why;
use std::collections::BTreeMap;

/// psql's options that take no value, and those that take one (in the next word, after `=` for
/// a long one, or joined to a short one).
const PSQL: (&[&str], &[&str]) = (
    &[
        "-q",
        "--quiet",
        "-X",
        "--no-psqlrc",
        "-A",
        "--no-align",
        "-t",
        "--tuples-only",
        "-x",
        "--expanded",
        "-a",
        "--echo-all",
        "-b",
        "--echo-errors",
        "-e",
        "--echo-queries",
        "-E",
        "--echo-hidden",
        "-1",
        "--single-transaction",
        "-w",
        "--no-password",
        "-W",
        "--password",
        "--csv",
        "-H",
        "--html",
        "-z",
        "--field-separator-zero",
        "-0",
        "--record-separator-zero",
        "-V",
        "--version",
    ],
    &[
        "-h",
        "--host",
        "-p",
        "--port",
        "-U",
        "--username",
        "-d",
        "--dbname",
        "-c",
        "--command",
        "-v",
        "--set",
        "--variable",
        "-F",
        "--field-separator",
        "-R",
        "--record-separator",
    ],
);

/// mysql's (and mariadb's), as [`PSQL`].
const MYSQL: (&[&str], &[&str]) = (
    &[
        "-N",
        "--skip-column-names",
        "-B",
        "--batch",
        "-s",
        "--silent",
        "-t",
        "--table",
        "-v",
        "--verbose",
        "-f",
        "--force",
        "-r",
        "--raw",
        "-E",
        "--vertical",
        "-V",
        "--version",
        "--no-auto-rehash",
        "-A",
    ],
    &[
        "-u",
        "--user",
        "-h",
        "--host",
        "-P",
        "--port",
        "-D",
        "--database",
        "-e",
        "--execute",
        "--protocol",
        "--ssl-mode",
        "--default-character-set",
    ],
);

/// sqlite3's.
const SQLITE: (&[&str], &[&str]) = (
    &[
        "-batch",
        "-bail",
        "-csv",
        "-json",
        "-line",
        "-list",
        "-box",
        "-table",
        "-markdown",
        "-header",
        "-noheader",
        "-readonly",
        "-echo",
        "-column",
        "-html",
        "-quote",
        "-tabs",
        "-ascii",
        "-version",
    ],
    &["-separator", "-nullvalue", "-newline"],
);

/// Words in SQL that run a program, write a file or read another file of commands.
const SQL_WORDS: &[&str] = &[
    "copy",
    "program",
    "system",
    "outfile",
    "dumpfile",
    "lo_export",
    "lo_import",
    "edit",
    "writefile",
    "load_extension",
    "extension",
    "language",
    "do",
    "pager",
    "tee",
    "source",
];

/// The database clients this reads.
pub(in crate::inputs::paths::strict) fn is_client(program: &str) -> bool {
    matches!(program, "psql" | "mysql" | "mariadb" | "sqlite3")
}

/// Refuses the database client `program` with `args` unless every option is known and its SQL
/// runs nothing on the runner.
pub(super) fn check(
    program: &str,
    args: &[Word],
    at: usize,
    env: &BTreeMap<String, String>,
) -> Result<(), Refusal> {
    let texts: Vec<String> = args.iter().map(|word| substituted(word, env)).collect();
    let (switches, values) = match program {
        "psql" => PSQL,
        "sqlite3" => SQLITE,
        _ => MYSQL,
    };
    let mut index = 0;
    // sqlite3's first word is the database file (`./app.db`); every other is SQL or a
    // dot-command.
    let mut database = program == "sqlite3";
    while let Some(text) = texts.get(index).map(String::as_str) {
        index += 1;
        let next = texts.get(index).map_or("", String::as_str);
        if !text.starts_with('-') || text == "-" {
            if !std::mem::take(&mut database) {
                check_sql(text, at)?;
            }
            continue;
        }
        // mysql's password is joined to its option or not given (`-psecret`, `-p` asks for it):
        // the next word is never its value.
        let password = matches!(program, "mysql" | "mariadb")
            && (text.starts_with("-p") || text == "--password" || text.starts_with("--password="));
        if switches.contains(&text) || password {
            continue;
        }
        if values.contains(&text) {
            check_sql(next, at)?;
            index += 1;
            continue;
        }
        let joined = values.iter().find_map(|option| {
            let rest = text.strip_prefix(option)?;
            if option.starts_with("--") {
                rest.strip_prefix('=')
            } else {
                (program != "sqlite3").then_some(rest)
            }
        });
        match joined {
            Some(value) => check_sql(value, at)?,
            None => return Err((Why::DatabaseRuns, at)),
        }
    }
    Ok(())
}

/// Whether each expansion in `word` is a `$NAME` or `${NAME}` inside double quotes whose value
/// `env` gives, so bash puts that value in as it stands: no split, no glob, nothing run. Any other
/// expansion, a `$` or backtick quoted to be text, or a glob, leaves it unseen.
pub(in crate::inputs::paths::strict) fn known_word(
    word: &Word,
    env: &BTreeMap<String, String>,
) -> bool {
    if word.expansions.is_empty() || word.glob || word.braced {
        return false;
    }
    let all_known = (word.expansions.iter().zip(&word.quoted)).all(|(range, quoted)| {
        *quoted && variable(&word.text[range.clone()]).is_some_and(|name| env.contains_key(name))
    });
    let stray = word.text.char_indices().any(|(at, c)| {
        matches!(c, '$' | '`') && !word.expansions.iter().any(|range| range.contains(&at))
    });
    all_known && !stray
}

/// The name of `$NAME` or `${NAME}`, and nothing else (`${NAME:-x}`, `$(…)`, `$1`).
fn variable(text: &str) -> Option<&str> {
    let rest = text.strip_prefix('$')?;
    let name = rest
        .strip_prefix('{')
        .and_then(|inner| inner.strip_suffix('}'))
        .unwrap_or(rest);
    let plain = !name.is_empty()
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    plain.then_some(name)
}

/// `word`'s text with each expansion [`known_word`] reads replaced by its value; any other
/// word as it stands.
fn substituted(word: &Word, env: &BTreeMap<String, String>) -> String {
    if !known_word(word, env) {
        return word.text.clone();
    }
    let mut out = String::new();
    let mut from = 0;
    for range in &word.expansions {
        out.push_str(&word.text[from..range.start]);
        let name = variable(&word.text[range.clone()]).unwrap_or_default();
        out.push_str(env.get(name).map_or("", String::as_str));
        from = range.end;
    }
    out.push_str(&word.text[from..]);
    out
}

/// Refuses SQL (or a value) holding a client command (a backslash, a line starting with `.`), a
/// pipe to a program, or one of [`SQL_WORDS`].
fn check_sql(text: &str, at: usize) -> Result<(), Refusal> {
    let command = text.contains('\\')
        || text
            .split(['\n', ';'])
            .any(|line| line.trim_start().starts_with('.'));
    let word = text
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .any(|word| SQL_WORDS.contains(&word.to_ascii_lowercase().as_str()));
    if command || word {
        return Err((Why::DatabaseRuns, at));
    }
    Ok(())
}
