//! Links a step makes, named or copied (#560 review, #580). `ln -s` names its link; a copy, a
//! move or a hard link of a link makes another one (`cp -P a/b/up up4`, `mv`, `rsync -a`,
//! GNU `ln` hard-linking the link itself), whose text reads from its new place. cigen can't
//! tell here which sources are links, so it records each copy for the step walk, which knows
//! the job's links and the checkout's.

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
}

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
    if !matches!(name, "cp" | "mv" | "rsync" | "ln" | "link") {
        return None;
    }
    let mut target_dir = None;
    let mut operands = Vec::new();
    let mut words = args.iter().map(|word| word.trim_matches(['"', '\'']));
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
    }
}
