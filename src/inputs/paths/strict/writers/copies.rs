//! Links a step makes, named or copied (#560 review, #580). `ln -s` names its link; a copy, a
//! move or a hard link of a link makes another one (`cp -P a/b/up up4`, `mv`, `git mv`, `rsync
//! -a`, macOS's `ditto`, GNU `ln` hard-linking the link itself), whose text reads from its new
//! place. cigen can't tell here which sources are links, so it records each copy for the step
//! walk, which knows the job's links and the checkout's. An archive may hold links cigen can't
//! see (#588), so an extraction records where it lands ([`super::extracts`]).

/// A link a step makes, as written from the command's directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::inputs) enum Made {
    /// A symbolic link made by name (`ln -s ../.. a/b/up`).
    Link(String),
    /// A copy, move or hard link: each source that is a link, or a folder holding one, leaves
    /// one where it lands. `onto` is the destination as a name (`cp a b` makes `b`), `into` a
    /// folder the source lands in by its own name (`cp a dir/` makes `dir/a`).
    Copy {
        sources: Vec<String>,
        onto: Option<String>,
        into: Option<String>,
    },
    /// An archive extracted into a folder (`""` for the command's own), or anywhere (`None`):
    /// any path under it may go through a link the archive held. Any other write that may make
    /// a link, at a place cigen can't tell, is anywhere too ([`super::extracts`]).
    Extract(Option<String>),
    /// Where a link a trusted step cigen couldn't read may have copied or made (#999): under the
    /// literal folder its destination starts with (`plugins/` of `"plugins/$(…)/gems"`), or
    /// anywhere (`""`). The trust doesn't set it aside, as it doesn't for a link a step it reads
    /// copies (#580).
    Unread(String),
}

/// Where a copy lands when cigen can't place its destination: anywhere.
use crate::inputs::paths::ANYWHERE;

/// Short options that take a value, by program.
fn value_letters(name: &str) -> &'static str {
    match name {
        "rsync" => "efBTM",
        _ => "tS",
    }
}

/// Long options that take a value as the next word, unless written with `=`.
const VALUE_LONG: &[&str] = &[
    "--target-directory",
    "--suffix",
    "--backup-dir",
    "--temp-dir",
    "--partial-dir",
    "--compare-dest",
    "--copy-dest",
    "--link-dest",
    "--exclude",
    "--include",
    "--exclude-from",
    "--include-from",
    "--files-from",
    "--filter",
    "--rsh",
    "--chmod",
    "--chown",
    "--log-file",
    "--timeout",
];

/// What `name` (`cp`, `mv`, `rsync`, or `ln` without `-s`) with `args` copies where, or None
/// for another program or a symbolic `ln` (its text is no copy: [`super::links::made`]).
pub(super) fn copy(name: &str, args: &[String]) -> Option<Made> {
    if name == "git" {
        // `git mv`, after git's own options: `-c` and `--config-env` take a value, and any other
        // that does is refused before this (`git_writes`).
        let (subcommand, rest) = super::extracts::git_subcommand(args)?;
        return (subcommand == "mv").then(|| copy("mv", rest)).flatten();
    }
    if name == "ditto" {
        return ditto(args);
    }
    if !matches!(name, "cp" | "mv" | "rsync" | "ln" | "link") {
        return None;
    }
    // Words read as the shell reads them. A source cigen can't place may be any link, so the
    // copy may leave one anywhere; a destination it can't place is where a link lands, which
    // is anywhere only when a source is one ([`ANYWHERE`] there).
    let last = args.len().saturating_sub(1);
    let mut plain = Vec::new();
    for (at, word) in args.iter().enumerate() {
        match unquoted(word) {
            Some(word) => plain.push(word),
            None if at == last
                || args.get(at.wrapping_sub(1)).is_some_and(|before| {
                    matches!(before.as_str(), "-t" | "--target-directory")
                })
                || word.starts_with("--target-directory=") =>
            {
                plain.push(ANYWHERE.to_string())
            }
            None => return Some(Made::Extract(None)),
        }
    }
    let args = plain.as_slice();
    let mut target_dir = None;
    let mut operands = Vec::new();
    let mut words = args.iter().map(String::as_str);
    let mut options_end = false;
    while let Some(word) = words.next() {
        if options_end || !word.starts_with('-') || word == "-" {
            operands.push(word.to_string());
        } else if word == "--" {
            options_end = true;
        } else if let Some(long) = word.strip_prefix("--") {
            let (option, value) = long
                .split_once('=')
                .map_or((long, None), |(o, v)| (o, Some(v)));
            let option = format!("--{option}");
            let value = match value {
                Some(value) => Some(value.to_string()),
                None if VALUE_LONG.contains(&option.as_str()) => words.next().map(str::to_string),
                None => None,
            };
            if option == "--target-directory" {
                target_dir = value;
            } else if option == "--symbolic" && name == "ln" {
                return None;
            }
        } else {
            let letters = &word[1..];
            for (at, letter) in letters.char_indices() {
                if letter == 's' && name == "ln" {
                    return None;
                }
                if value_letters(name).contains(letter) {
                    let rest = &letters[at + letter.len_utf8()..];
                    let value = if rest.is_empty() {
                        words.next().map(str::to_string)
                    } else {
                        Some(rest.to_string())
                    };
                    if letter == 't' && name != "rsync" {
                        target_dir = value;
                    }
                    break;
                }
            }
        }
    }
    // A remote rsync path (`host:dir`) is no file here: a copy to one makes nothing here.
    let remote = |operand: &String| {
        operand
            .split_once(':')
            .is_some_and(|(host, _)| !host.is_empty() && !host.contains('/'))
    };
    if target_dir.is_none() && operands.last().is_some_and(remote) {
        return None;
    }
    operands.retain(|operand| !remote(operand));
    let made = match (target_dir, operands.as_slice()) {
        (Some(dir), sources) => Made::Copy {
            sources: sources.to_vec(),
            onto: None,
            into: Some(dir),
        },
        (None, []) => return None,
        // `ln x` links `x` here by its own name; a lone `cp` or `mv` operand copies nothing.
        (None, [source]) if name == "ln" => Made::Copy {
            sources: vec![source.clone()],
            onto: None,
            into: Some(String::new()),
        },
        (None, [_]) => return None,
        (None, [sources @ .., destination]) => Made::Copy {
            sources: sources.to_vec(),
            onto: Some(destination.clone()),
            into: Some(destination.clone()),
        },
    };
    Some(made)
}

/// A `cp -s` (`--symbolic-link`, or a cluster holding `s`) with `args` as `ln -s`'s words: it
/// makes a symbolic link at each destination, whether or not its source is one (#999's review).
/// `-r` and `-R` copy folders, which `ln` would read as `--relative`, so they're dropped. None for
/// any other command.
pub(super) fn symbolic_copy(name: &str, args: &[String]) -> Option<Vec<String>> {
    if name != "cp" {
        return None;
    }
    let mut symbolic = false;
    let mut words = Vec::new();
    let mut options_end = false;
    for word in args {
        let text = word.trim_matches(['"', '\'']);
        if options_end || !text.starts_with('-') || text == "-" {
            words.push(word.clone());
        } else if text == "--" {
            options_end = true;
            words.push(word.clone());
        } else if text == "--symbolic-link" {
            symbolic = true;
            words.push("-s".to_string());
        } else if text == "--recursive" {
            continue;
        } else if text.starts_with("--") {
            words.push(word.clone());
        } else {
            // A value after `t` or `S` is kept whole (`-tdir`, `-S.bak`).
            let letters = &text[1..];
            let end = letters.find(['t', 'S']).unwrap_or(letters.len());
            symbolic |= letters[..end].contains('s');
            let kept: String = letters[..end]
                .chars()
                .filter(|c| !matches!(c, 'r' | 'R'))
                .collect();
            let cluster = format!("{kept}{}", &letters[end..]);
            if !cluster.is_empty() {
                words.push(format!("-{cluster}"));
            }
        }
    }
    symbolic.then_some(words)
}

/// `word` as the shell reads it, quotes removed, or None where cigen can't tell: a quote of one
/// kind inside the other or left open, or anything the shell expands (`$`, a backtick, a glob,
/// a brace, a backslash). A word outside the project (`$HOME/x`, `"$RUNNER_TEMP"`) reads as
/// `~`, which names no project path.
pub(super) fn unquoted(word: &str) -> Option<String> {
    if word.contains('\'') && word.contains('"') {
        return None;
    }
    if word.matches(['\'', '"']).count() % 2 == 1 {
        return None;
    }
    let bare: String = word.chars().filter(|c| !matches!(c, '\'' | '"')).collect();
    for home in [
        "$HOME",
        "${HOME}",
        "$RUNNER_TEMP",
        "${RUNNER_TEMP}",
        "$RUNNER_TOOL_CACHE",
        "${RUNNER_TOOL_CACHE}",
    ] {
        if let Some(rest) = bare.strip_prefix(home)
            && (rest.is_empty() || rest.starts_with('/'))
            && !rest.contains(['$', '`'])
            && !rest.split('/').any(|part| part == "..")
        {
            return Some(format!("~{rest}"));
        }
    }
    (!bare.contains(['$', '`', '*', '?', '[', ']', '{', '}', '\\'])).then_some(bare)
}

/// macOS's `ditto`: a copy of each source's contents into the destination (`ditto a/b x` makes
/// `x/up` of `a/b/up`), or of each source by name with `--keepParent`. `-c` makes an archive,
/// and `-x` extracts one ([`super::extracts::extracted`]).
fn ditto(args: &[String]) -> Option<Made> {
    let mut operands = Vec::new();
    let mut keep_parent = false;
    let mut words = args.iter().map(String::as_str);
    while let Some(word) = words.next() {
        match word {
            "--keepParent" => keep_parent = true,
            "--bom" | "--arch" => {
                words.next();
            }
            "-c" | "-x" => return None,
            word if word.starts_with('-') => {}
            word => operands.push(word.to_string()),
        }
    }
    let (destination, sources) = operands.split_last()?;
    if sources.is_empty() {
        return None;
    }
    Some(if keep_parent {
        Made::Copy {
            sources: sources.to_vec(),
            onto: None,
            into: Some(destination.clone()),
        }
    } else {
        Made::Copy {
            sources: sources.to_vec(),
            onto: Some(destination.clone()),
            into: None,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::{Made, copy};

    fn of(name: &str, line: &str) -> Option<Made> {
        copy(
            name,
            &line.split(' ').map(str::to_string).collect::<Vec<_>>(),
        )
    }

    fn made(sources: &[&str], onto: Option<&str>, into: Option<&str>) -> Option<Made> {
        Some(Made::Copy {
            sources: sources.iter().map(|s| s.to_string()).collect(),
            onto: onto.map(str::to_string),
            into: into.map(str::to_string),
        })
    }

    #[test]
    fn a_copy_names_its_sources_and_where_they_land() {
        assert_eq!(
            of("cp", "-P a/b/up up4"),
            made(&["a/b/up"], Some("up4"), Some("up4"))
        );
        assert_eq!(
            of("cp", "-a -t dist a/up b"),
            made(&["a/up", "b"], None, Some("dist"))
        );
        assert_eq!(
            of("mv", "--target-directory=dist a/up"),
            made(&["a/up"], None, Some("dist"))
        );
        assert_eq!(
            of("mv", "-S .bak a/up up4"),
            made(&["a/up"], Some("up4"), Some("up4"))
        );
        assert_eq!(
            of("rsync", "-a -e ssh a/ host:b"),
            None,
            "only a remote destination"
        );
        assert_eq!(
            of("rsync", "-a --exclude x a/ b"),
            made(&["a/"], Some("b"), Some("b"))
        );
        assert_eq!(
            of("ln", "a/b/up up5"),
            made(&["a/b/up"], Some("up5"), Some("up5"))
        );
        assert_eq!(of("ln", "a/b/up"), made(&["a/b/up"], None, Some("")));
        assert_eq!(
            of("ln", "-s ../.. up"),
            None,
            "a symbolic link is named, not copied"
        );
        assert_eq!(of("tar", "-cf x.tar a"), None);
        assert_eq!(
            of("git", "mv a/b/up up4"),
            made(&["a/b/up"], Some("up4"), Some("up4"))
        );
        assert_eq!(of("git", "--no-pager status"), None);
        assert_eq!(
            of("git", "-c user.name=x mv a/b/up up4"),
            made(&["a/b/up"], Some("up4"), Some("up4"))
        );
        assert_eq!(
            of("cp", "-P a/b/up \"out\""),
            made(&["a/b/up"], Some("out"), Some("out"))
        );
        assert_eq!(
            of("cp", "-P a/b/up \"$X\""),
            made(&["a/b/up"], Some("\u{0}"), Some("\u{0}"))
        );
        assert_eq!(of("cp", "-P \"$X\" up4"), Some(Made::Extract(None)));
        assert_eq!(of("curl", "-H \"A:$X\" https://example.com"), None);
        assert_eq!(
            of("mv", "--target-directory=\"dist\" a/up"),
            made(&["a/up"], None, Some("dist"))
        );
        assert_eq!(of("ditto", "-V a/b x"), made(&["a/b"], Some("x"), None));
        assert_eq!(
            of("ditto", "--keepParent a/b x"),
            made(&["a/b"], None, Some("x"))
        );
        assert_eq!(of("ditto", "-c -k a out.zip"), None);
        let ln = |line: &str| {
            super::symbolic_copy(
                "cp",
                &line.split(' ').map(str::to_string).collect::<Vec<_>>(),
            )
            .map(|words| words.join(" "))
        };
        assert_eq!(ln("-s /etc/hosts h").as_deref(), Some("-s /etc/hosts h"));
        assert_eq!(ln("-rs a b").as_deref(), Some("-s a b"));
        assert_eq!(ln("--symbolic-link -R a b").as_deref(), Some("-s a b"));
        assert_eq!(ln("-st dir a").as_deref(), Some("-st dir a"));
        assert_eq!(ln("-a a b"), None);
        assert_eq!(ln("-S.orig a b"), None);
    }
}
