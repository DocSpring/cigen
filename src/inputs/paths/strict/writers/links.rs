//! Where a symbolic link's text leads (#551). `ln -s ../build/models data/models` makes a link
//! in `data/` whose text `../build/models` is read from `data/`, where the link lives, not from
//! the directory `ln` runs in: it leads to `build/models`, in the project. Read from the step's
//! directory, the text seemed to climb out, and the step was refused; `ln -s build/models
//! data/models` seemed to stay in, and leads to `data/build/models`.

/// `ln`'s options and operands, or None when an option's value is missing.
fn parse(args: &[String]) -> Option<Ln> {
    let mut symbolic = false;
    let mut relative = false;
    let mut target_dir: Option<String> = None;
    let mut operands = Vec::new();
    let mut words = args.iter();
    let mut options_end = false;
    while let Some(word) = words.next() {
        let text = word.trim_matches(['"', '\'']);
        if options_end || !text.starts_with('-') || text == "-" {
            operands.push(text.to_string());
            continue;
        }
        if text == "--" {
            options_end = true;
            continue;
        }
        if let Some(long) = text.strip_prefix("--") {
            let (name, value) = long
                .split_once('=')
                .map_or((long, None), |(n, v)| (n, Some(v)));
            let is = |full: &str| name.len() >= 2 && full.starts_with(name);
            if is("symbolic") {
                symbolic = true;
            } else if is("relative") {
                relative = true;
            } else if is("target-directory") {
                target_dir = Some(match value {
                    Some(value) => value.to_string(),
                    None => words.next()?.trim_matches(['"', '\'']).to_string(),
                });
            } else if is("suffix") && value.is_none() {
                words.next()?;
            }
            continue;
        }
        // A cluster of letters: `t` and `S` take the rest, or the next word, as their value.
        let letters = &text[1..];
        for (at, letter) in letters.char_indices() {
            match letter {
                's' => symbolic = true,
                'r' => relative = true,
                't' | 'S' => {
                    let rest = &letters[at + 1..];
                    let value = if rest.is_empty() {
                        words.next()?.trim_matches(['"', '\'']).to_string()
                    } else {
                        rest.to_string()
                    };
                    if letter == 't' {
                        target_dir = Some(value);
                    }
                    break;
                }
                _ => {}
            }
        }
    }
    Some(Ln {
        symbolic,
        relative,
        target_dir,
        operands,
    })
}

/// An `ln` command's options and operands, as [`parse`] reads them.
struct Ln {
    symbolic: bool,
    relative: bool,
    target_dir: Option<String>,
    operands: Vec<String>,
}

/// The paths `ln`'s operands `texts` lead to, read where each link lives, when `args` (every
/// argument, options included) make symbolic links whose text isn't read from the step's
/// directory; None for any other `ln` (a hard link, or `-r`, which reads its text from there),
/// whose operands are paths as written. Each link text comes with every directory its link may
/// be in: a destination that may be a directory holds the link, and one that may be a file is
/// its name. A destination is a path as written.
pub(super) fn placed(args: &[String]) -> Option<Vec<String>> {
    let Ln {
        symbolic,
        relative,
        target_dir,
        operands,
    } = parse(args)?;
    if !symbolic || relative {
        return None;
    }
    let (texts, homes): (&[String], Vec<String>) = match (&target_dir, operands.as_slice()) {
        (Some(dir), texts) => (texts, vec![dir.clone()]),
        // `ln -s ../x` makes `x` here.
        (None, [] | [_]) => return Some(operands),
        (None, [texts @ .., destination]) => {
            let parent = destination
                .trim_end_matches('/')
                .rsplit_once('/')
                .map_or(String::new(), |(parent, _)| parent.to_string());
            (texts, vec![parent, destination.clone()])
        }
    };
    let mut placed: Vec<String> = target_dir.iter().cloned().collect();
    if target_dir.is_none() {
        placed.extend(operands.last().cloned());
    }
    for text in texts {
        // An absolute text, or one that expands, is checked as written.
        if text.starts_with(['/', '~', '$']) {
            placed.push(text.clone());
            continue;
        }
        for home in &homes {
            placed.push(match home.trim_end_matches('/') {
                "" | "." => text.clone(),
                home => format!("{home}/{text}"),
            });
        }
    }
    Some(placed)
}

/// The names of the symbolic links `args` make (`-r` too), as paths written from the command's
/// directory: each counts as a link for the rest of the job, since the system follows it where
/// cigen's lexical `..` doesn't (#560 review). A destination that may be a directory gives both
/// readings: the link itself, and one inside it named after the text's last part.
pub(super) fn made(args: &[String]) -> Vec<String> {
    let Some(Ln {
        symbolic: true,
        target_dir,
        operands,
        ..
    }) = parse(args)
    else {
        return Vec::new();
    };
    let base = |text: &str| -> String {
        let text = text.trim_end_matches('/');
        text.rsplit_once('/')
            .map_or(text, |(_, name)| name)
            .to_string()
    };
    let inside = |dir: &str, text: &str| match dir.trim_end_matches('/') {
        "" | "." => base(text),
        dir => format!("{dir}/{}", base(text)),
    };
    let names: Vec<String> = match (&target_dir, operands.as_slice()) {
        (Some(dir), texts) => texts.iter().map(|text| inside(dir, text)).collect(),
        (None, []) => Vec::new(),
        (None, [text]) => vec![base(text)],
        (None, [texts @ .., destination]) => {
            let mut names = vec![destination.trim_end_matches('/').to_string()];
            names.extend(texts.iter().map(|text| inside(destination, text)));
            names
        }
    };
    // `ln` makes no link named `.` or `..` (a text such as `../..` has no name to give one).
    (names.into_iter())
        .filter(|name| !matches!(name.rsplit('/').next(), Some("" | "." | "..")))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::placed;

    fn of(line: &str) -> Option<Vec<String>> {
        placed(&line.split(' ').map(str::to_string).collect::<Vec<_>>())
    }

    #[test]
    fn a_link_text_is_read_where_the_link_lives() {
        assert_eq!(
            of("-s ../build/models data/models").unwrap(),
            [
                "data/models",
                "data/../build/models",
                "data/models/../build/models"
            ]
        );
        assert_eq!(of("-sf ../x").unwrap(), ["../x"]);
        assert_eq!(
            of("-s -t data ../a b").unwrap(),
            ["data", "data/../a", "data/b"]
        );
        assert_eq!(
            of("--symbolic --target-directory=data ../a").unwrap(),
            ["data", "data/../a"]
        );
        assert_eq!(of("-s /etc/x data/x").unwrap(), ["data/x", "/etc/x"]);
    }

    #[test]
    fn the_links_made_are_named() {
        let made =
            |line: &str| super::made(&line.split(' ').map(str::to_string).collect::<Vec<_>>());
        assert_eq!(made("-s ../.. a/b/up2"), ["a/b/up2"]);
        assert_eq!(made("-sr ../x data/x"), ["data/x", "data/x/x"]);
        assert_eq!(made("-s -t a/b ../outdir"), ["a/b/outdir"]);
        assert_eq!(made("-sf ../q"), ["q"]);
        assert!(made("../a data/a").is_empty(), "a hard link");
    }

    #[test]
    fn a_hard_link_or_a_relative_one_is_read_as_written() {
        assert_eq!(of("../a data/a"), None);
        assert_eq!(of("-sr ../a data/a"), None);
        assert_eq!(of("-s --relative ../a data/a"), None);
    }
}
