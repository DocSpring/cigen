//! Whether a sed command can run a command: GNU sed's `e` command and the `e` flag of `s`
//! run their text as shell, and a script file (`-f`) is text cigen doesn't read.

/// Whether `sed` with these arguments runs nothing but sed.
pub(super) fn is_plain(args: &[String]) -> bool {
    let mut scripts: Vec<&str> = Vec::new();
    let mut index = 0;
    while let Some(arg) = args.get(index) {
        let arg = arg.as_str();
        if arg == "-f" || arg.starts_with("--file") {
            return false;
        }
        if arg == "-e" || arg == "--expression" {
            scripts.extend(args.get(index + 1).map(String::as_str));
            index += 2;
            continue;
        }
        if let Some(script) = arg.strip_prefix("--expression=") {
            scripts.push(script);
        } else if arg.starts_with("-i") || arg.starts_with("--") {
            // `-i.bak` has a suffix, not flags.
        } else if arg.len() > 1 && arg.starts_with('-') {
            let flags = &arg[1..];
            if let Some(at) = flags.find(['e', 'f']) {
                if flags[at..].starts_with('f') {
                    return false;
                }
                // `-ne script`, or `-nes/a/b/` with the script attached.
                let attached = &flags[at + 1..];
                if attached.is_empty() {
                    scripts.extend(args.get(index + 1).map(String::as_str));
                    index += 1;
                } else {
                    scripts.push(attached);
                }
            }
        }
        index += 1;
    }
    if scripts.is_empty() {
        // Without `-e`, the first word that isn't an option is the script.
        scripts.extend(
            args.iter()
                .find(|arg| !arg.starts_with('-'))
                .map(String::as_str),
        );
    }
    scripts.into_iter().all(script_is_plain)
}

/// Reads a sed script command by command; anything it can't follow counts as running.
fn script_is_plain(script: &str) -> bool {
    let chars: Vec<char> = script.chars().collect();
    let mut index = 0;
    while index < chars.len() {
        let c = chars[index];
        index += 1;
        match c {
            ' ' | '\t' | '\n' | ';' | '{' | '}' | '!' | ',' | '$' | '~' | '+' => {}
            '0'..='9' => {}
            '#' => index = skip_to(&chars, index, '\n'),
            '/' | '\\' => {
                // An address: `/re/` or `\cREc`.
                let delimiter = if c == '\\' {
                    let Some(&d) = chars.get(index) else {
                        return false;
                    };
                    index += 1;
                    d
                } else {
                    '/'
                };
                match past(&chars, index, delimiter, 1) {
                    Some(next) => index = next,
                    None => return false,
                }
                // `I` and `M` modify an address.
                while matches!(chars.get(index), Some('I' | 'M')) {
                    index += 1;
                }
            }
            's' | 'y' => {
                let Some(&delimiter) = chars.get(index) else {
                    return false;
                };
                let Some(next) = past(&chars, index + 1, delimiter, 2) else {
                    return false;
                };
                index = next;
                if c == 's' {
                    while let Some(flag) = chars.get(index).filter(|f| f.is_ascii_alphanumeric()) {
                        if *flag == 'e' {
                            return false;
                        }
                        if *flag == 'w' {
                            break; // the rest is a file name
                        }
                        index += 1;
                    }
                }
                if matches!(chars.get(index), Some('w')) {
                    index = skip_to(&chars, index, '\n');
                }
            }
            'e' => return false,
            // Text or a file name to the end of the line.
            'a' | 'i' | 'c' | 'r' | 'R' | 'w' | 'W' => index = skip_to(&chars, index, '\n'),
            // A label to the end of the command.
            'b' | 't' | 'T' | ':' => {
                while index < chars.len() && !matches!(chars[index], ';' | '\n' | '}') {
                    index += 1;
                }
            }
            c if c.is_ascii_alphabetic() || c == '=' => {}
            _ => return false,
        }
    }
    true
}

fn skip_to(chars: &[char], from: usize, end: char) -> usize {
    chars[from..]
        .iter()
        .position(|c| *c == end)
        .map_or(chars.len(), |at| from + at + 1)
}

/// The index after the `count`th unescaped `delimiter` from `from`.
fn past(chars: &[char], from: usize, delimiter: char, count: usize) -> Option<usize> {
    let mut seen = 0;
    let mut index = from;
    while index < chars.len() {
        match chars[index] {
            '\\' => index += 1,
            c if c == delimiter => {
                seen += 1;
                if seen == count {
                    return Some(index + 1);
                }
            }
            _ => {}
        }
        index += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(args: &[&str]) -> bool {
        is_plain(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn substitutions_and_prints_are_plain() {
        assert!(plain(&["-i", "s/a/b/g", "f"]));
        assert!(plain(&["-i.bak", "-e", "s|a b|c;d|", "-e", "/x/d", "f"]));
        assert!(plain(&["-n", "1,/end/p"]));
        assert!(plain(&["-E", "s/version = .*/version = 1/w out.txt", "f"]));
        assert!(plain(&["-ne", "s/a/b/p"]));
        assert!(plain(&["/^#/!s/x/y/;$a\\", "f"]));
    }

    #[test]
    fn e_and_script_files_run_commands() {
        assert!(!plain(&["s/x/make/e", "f"]));
        assert!(!plain(&["-e", "1e make", "f"]));
        assert!(!plain(&["-n", "-e", "/x/ { e make\n}"]));
        assert!(!plain(&["-f", "script.sed", "f"]));
        assert!(!plain(&["--file=script.sed", "f"]));
        assert!(!plain(&["-nf", "script.sed"]));
        assert!(!plain(&["s/unterminated", "f"]));
    }
}
