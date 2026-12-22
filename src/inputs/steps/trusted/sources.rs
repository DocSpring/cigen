//! Whether a step runs text in its own shell that cigen doesn't read (#903).

mod literal;
mod split;

pub(in crate::inputs::steps) use literal::accepted;

/// The shell words that may start a command before the command itself (`then . ./env.sh`,
/// `builtin source env.sh`).
const LEADERS: [&str; 11] = [
    "then", "do", "else", "elif", "if", "while", "until", "!", "time", "builtin", "command",
];

/// Whether a step's `text` runs text in its own shell that cigen doesn't read: a script it
/// sources (`source env.sh`, `. ./env.sh`) or an `eval`. That text may move the shell, export
/// what a later command reads, or define a function in place of one (`docker() { ...; }`), so
/// the step's own words no longer say what it reads. The command may follow a leader
/// ([`LEADERS`], `time -p`), assignments (`FOO=1 source env.sh`) and redirections
/// (`2>/dev/null . env.sh`), and its name may be quoted. Only a command's own word counts: a
/// `.` another command is given (`docker build -t "a:${H}" .`) is an argument (#925). Text
/// whose quoting doesn't balance is cut at every separator, quoted or not, and any word of a
/// piece that leaves a quote open counts.
pub(in crate::inputs::steps) fn sources(text: &str) -> bool {
    match split::commands(text) {
        Some(commands) => commands.iter().any(|command| match shell_words(command) {
            Some(words) => first_command(&words).is_some_and(runs_text),
            None => any_word(command),
        }),
        None => cut_anywhere(text),
    }
}

/// Whether any word of `command`, its quotes taken out, is one of the commands.
fn any_word(command: &str) -> bool {
    (command.split_whitespace()).any(|word| runs_text(&word.replace(['\'', '"', '\\'], "")))
}

/// [`sources`] for text whose quoting doesn't balance: cut at every separator.
fn cut_anywhere(text: &str) -> bool {
    commands(text).any(|command| match shell_words(command) {
        Some(words) => first_command(&words).is_some_and(runs_text),
        // A quote this piece doesn't close (a separator inside quotes split it): any word
        // that is one of the commands counts.
        None => any_word(command),
    })
}

/// `text` cut at every character that may end a command, except the `&` of a redirection
/// (`2>&1`, `&>log`).
fn commands(text: &str) -> impl Iterator<Item = &str> {
    let bytes = text.as_bytes();
    let mut start = 0;
    let mut cuts = Vec::new();
    for (at, &byte) in bytes.iter().enumerate() {
        let redirects = byte == b'&'
            && (at
                .checked_sub(1)
                .is_some_and(|before| matches!(bytes[before], b'<' | b'>'))
                || bytes.get(at + 1) == Some(&b'>'));
        if b"\n;&|(){}`".contains(&byte) && !redirects {
            cuts.push(&text[start..at]);
            start = at + 1;
        }
    }
    cuts.push(&text[start..]);
    cuts.into_iter()
}

/// The scripts a step's `text` sources, as written (`scripts/versions.sh`), when every command
/// of it that runs text cigen doesn't read ([`sources`]) is `source PATH` or `. PATH` alone: no
/// `eval`, leader, assignment or redirection, and PATH a relative path with a `/` (bash looks a
/// bare name up on `PATH` first) of letters, digits and `_.-`, quoted or not, with no `..`.
/// Each comes before any other command but `set` with options, so nothing in the step can
/// change a script before it's sourced. Any other form, or quoting that doesn't balance, is
/// None: the step hashes every file (#904).
pub(in crate::inputs::steps) fn sourced_paths(text: &str) -> Option<Vec<String>> {
    let mut paths = Vec::new();
    let mut ran = false;
    for command in split::commands(text)? {
        let words = shell_words(&command)?;
        if !first_command(&words).is_some_and(runs_text) {
            ran |= !words.is_empty() && !sets_options(&words);
            continue;
        }
        if ran {
            return None;
        }
        let raw: Vec<&str> = command.split_whitespace().collect();
        let [word, path] = raw.as_slice() else {
            return None;
        };
        if !matches!(*word, "source" | ".") {
            return None;
        }
        let path = ['"', '\'']
            .into_iter()
            .find_map(|quote| path.strip_prefix(quote)?.strip_suffix(quote))
            .unwrap_or(path);
        let plain = |c: char| c.is_ascii_alphanumeric() || "_.-/".contains(c);
        // An empty part is a leading, doubled or trailing `/`.
        if !path.chars().all(plain)
            || !path.contains('/')
            || (path.split('/')).any(|part| part.is_empty() || part == "..")
        {
            return None;
        }
        paths.push(path.to_string());
    }
    Some(paths)
}

/// Whether `words` is `set` with only options (`set -euo pipefail`, `set +x`), which changes
/// no file.
fn sets_options(words: &[String]) -> bool {
    let [set, options @ ..] = words else {
        return false;
    };
    set == "set"
        && !options.is_empty()
        && options.iter().all(|option| {
            (option.starts_with(['-', '+']) && option[1..].chars().all(|c| c.is_ascii_lowercase()))
                || matches!(
                    option.as_str(),
                    "errexit" | "nounset" | "pipefail" | "xtrace"
                )
        })
}

fn runs_text(word: &str) -> bool {
    matches!(word, "source" | "." | "eval")
}

/// The command word of `words`, past its leaders, assignments and redirections.
fn first_command(words: &[String]) -> Option<&str> {
    let mut words = words.iter().map(String::as_str).peekable();
    while let Some(word) = words.next() {
        if word == "time" && words.peek() == Some(&"-p") {
            words.next();
        } else if let Some(standalone) = redirection(word) {
            if standalone {
                words.next();
            }
        } else if !LEADERS.contains(&word) && !is_assignment(word) {
            return Some(word);
        }
    }
    None
}

/// Whether `word` is a redirection (`>log`, `2>/dev/null`, `<in`, `>&2`, `&>log`), and if so whether
/// its operator stands alone, so the next word is its target (`> log`).
fn redirection(word: &str) -> Option<bool> {
    let rest = word.trim_start_matches(|c: char| c.is_ascii_digit());
    let rest = rest.strip_prefix('&').unwrap_or(rest);
    if !rest.starts_with(['<', '>']) {
        return None;
    }
    let target = rest.trim_start_matches(['<', '>', '&', '|']);
    Some(target.is_empty())
}

/// Whether `word` is an assignment (`NAME=value`, `NAME+=value`).
fn is_assignment(word: &str) -> bool {
    let Some((name, _)) = word.split_once('=') else {
        return false;
    };
    let name = name.strip_suffix('+').unwrap_or(name);
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// `command`'s words with their quotes and escapes taken out (`FOO="a b"` is one word), or
/// `None` when a quote isn't closed.
fn shell_words(command: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut chars = command.chars();
    while let Some(c) = chars.next() {
        match c {
            c if c.is_whitespace() => words.extend(word.take()),
            '\\' => word.get_or_insert_default().extend(chars.next()),
            '\'' | '"' => {
                let word = word.get_or_insert_default();
                loop {
                    match chars.next() {
                        None => return None,
                        Some(end) if end == c => break,
                        Some('\\') if c == '"' => word.extend(chars.next()),
                        Some(inside) => word.push(inside),
                    }
                }
            }
            c => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    Some(words)
}

#[cfg(test)]
mod tests {
    use super::{sourced_paths, sources};

    #[test]
    fn a_plain_source_of_a_literal_path_first_is_read() {
        for (text, paths) in [
            ("source scripts/env.sh\nmake", vec!["scripts/env.sh"]),
            (". ./env.sh; make", vec!["./env.sh"]),
            (
                "source \"ci/env.sh\"\nsource 'ci/v.sh'",
                vec!["ci/env.sh", "ci/v.sh"],
            ),
            ("set -euo pipefail\nsource ci/env.sh", vec!["ci/env.sh"]),
            ("set -e\nset +x\n. ci/env.sh", vec!["ci/env.sh"]),
            ("make", vec![]),
        ] {
            assert_eq!(
                sourced_paths(text),
                Some(paths.iter().map(|p| p.to_string()).collect()),
                "{text}"
            );
        }
    }

    #[test]
    fn any_other_source_isnt_read() {
        for text in [
            "make\nsource ci/env.sh",
            "echo x > ci/env.sh\nsource ci/env.sh",
            "set -e; f() { :; }; source ci/env.sh",
            "source env.sh",
            "source /ci/env.sh",
            "source ci//env.sh",
            "source ci/../env.sh",
            "source ci/",
            "source $D/env.sh",
            "source \"$D/env.sh\"",
            "source ci/*.sh",
            "source ~/env.sh",
            "source ci/env.sh arg",
            "source ci/env.sh > /dev/null",
            "FOO=1 source ci/env.sh",
            "builtin source ci/env.sh",
            "if true; then source ci/env.sh; fi",
            "so\"urce\" ci/env.sh",
            "source ci/env.sh\neval x",
            "eval x",
            "source 'ci/env.sh",
            "set -o vi; source ci/env.sh",
        ] {
            assert_eq!(sourced_paths(text), None, "{text}");
        }
    }

    #[test]
    fn a_command_that_runs_unread_text_in_the_shell_sources() {
        for text in [
            "source scripts/env.sh",
            ". ./env.sh",
            "set -e\n  . env.sh\ndocker build img",
            "make && source env.sh",
            "if [ -f env.sh ]; then . env.sh; fi",
            "builtin source env.sh",
            "'source' env.sh",
            "so\"urce\" env.sh",
            "eval \"$(direnv export bash)\"",
            "(cd a; . env.sh)",
            "FOO=1 source env.sh",
            "A=1 B=2 . ./env.sh",
            "X=1 eval \"$cmd\"",
            "PATH+=:/opt/bin source env.sh",
            "FOO=\"a b\" source env.sh",
            ">log source env.sh",
            "2>/dev/null . env.sh",
            "<in eval x",
            "> log source env.sh",
            "2>&1 source env.sh",
            "&>/dev/null source env.sh",
            "time -p source env.sh",
            "echo \"a;b\" source env.sh; FOO=\"x;y\" source env.sh",
            // In a command substitution, quoted or not (#925).
            "echo \"$(. ./env.sh; echo x)\"",
            "X=\"${A:-$(source env.sh)}\"",
            "a `eval x` b",
            "docker build -t \"a:${H}\" .\n. ./env.sh",
            // Quoting that doesn't balance: any word counts.
            "echo \"a . env.sh",
        ] {
            assert!(sources(text), "{text}");
        }
    }

    #[test]
    fn a_word_that_only_names_one_doesnt() {
        for text in [
            "docker build -t app .",
            "cp -r . /out",
            "echo source",
            "npx tsc --sourceMap",
            "git log --source",
            "ls ./env.sh",
            "evaluate.sh",
            "FOO=1 echo source",
            "> log echo source",
            "time -p make source",
            "FOO=\"source\" make",
            // A build context beside a quoted variable (#925).
            "docker build -t \"a:${H}\" .\ndocker run \"a:${H}\"",
            "docker build -t \"a:$(git rev-parse HEAD)\" .",
            "docker build -t 'a:${H}' . && docker run \"a:${H}\"",
        ] {
            assert!(!sources(text), "{text}");
        }
    }
}
