//! The program a command runs once its path and its wrappers are taken off: `/bin/cp`,
//! `env LC_ALL=C cp`, `sudo -u root cp`, `timeout -k 1 30 cp` and `nohup env /bin/cp` all run
//! `cp`. The rules about what a program writes (`writers`, `written`) read the command this
//! gives them, so no spelling of a writer hides it.
//!
//! A wrapper's options are read from a short list. One that isn't on it (a long option with its
//! value in the next word, `env -S`) may hide the program, and the command is refused.

use super::lex::Word;

/// Programs that run the command after their options, and their short options that take a
/// value.
const WRAPPERS: &[(&str, &str)] = &[
    ("env", "uC"),
    ("sudo", "ughpCDRTUrt"),
    ("doas", "uC"),
    ("nice", "n"),
    ("timeout", "sk"),
    ("command", ""),
    ("exec", "a"),
    ("nohup", ""),
    ("setsid", ""),
    ("stdbuf", "ioe"),
    ("ionice", "cnp"),
    ("busybox", ""),
    ("chronic", ""),
    ("unbuffer", ""),
];

/// Long options of [`WRAPPERS`] that take no value.
const SWITCHES: &[&str] = &[
    "--ignore-environment",
    "--null",
    "--preserve-status",
    "--foreground",
    "--verbose",
    "--preserve-env",
    "--non-interactive",
    "--fork",
    "--wait",
];

/// Long options of [`WRAPPERS`] that take a value after `=`. Any other (`env --split-string=`,
/// `env --chdir=`) may hide or move the program.
const VALUED: &[&str] = &[
    "--unset",
    "--user",
    "--group",
    "--preserve-env",
    "--prompt",
    "--close-from",
    "--signal",
    "--kill-after",
    "--adjustment",
    "--input",
    "--output",
    "--error",
    "--class",
    "--classdata",
];

/// Short options of a wrapper that run a shell or move the program: `env -S` splits its text
/// into a command line, `sudo -s` and `-i` run a shell with the words after them, `sudo -D` moves.
fn hides(name: &str, letter: char) -> bool {
    match name {
        "env" => letter == 'S',
        "sudo" => matches!(letter, 's' | 'i' | 'D'),
        _ => false,
    }
}

/// A path's last part (`/usr/bin/git` is `git`).
pub(super) fn base(text: &str) -> &str {
    text.rsplit('/').next().unwrap_or(text)
}

/// Whether `text` is `NAME=value`.
fn assigns(text: &str) -> bool {
    text.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty()
            && !name.starts_with(|c: char| c.is_ascii_digit())
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

/// The program `name` with `args` runs and that program's arguments, or None when a wrapper's
/// option may hide it.
pub(super) fn unwrapped<'a>(name: &'a str, args: &'a [Word]) -> Option<(&'a str, &'a [Word])> {
    let mut name = base(name);
    let mut args = args;
    while let Some((_, values)) = WRAPPERS.iter().find(|(wrapper, _)| *wrapper == name) {
        // `timeout` takes how long before its command.
        let mut duration = name == "timeout";
        let mut options = true;
        let mut index = 0;
        loop {
            let Some(word) = args.get(index) else {
                return Some((name, &[]));
            };
            let text = word.text.as_str();
            index += 1;
            if options && text == "--" {
                options = false;
            } else if options && text.starts_with("--") {
                // Each spelled in full: a wrapper takes a long option abbreviated (`--sp=`).
                let known = match text.split_once('=') {
                    Some((option, _)) => VALUED.contains(&option),
                    None => SWITCHES.contains(&text),
                };
                if !known {
                    return None;
                }
            } else if options && text.starts_with('-') && text.len() > 1 {
                // The first option that takes a value has it in the rest of the cluster, or in
                // the next word.
                let value = text[1..].find(|c| values.contains(c));
                let letters = &text[1..value.map_or(text.len(), |at| at + 2)];
                if letters.chars().any(|letter| hides(name, letter)) {
                    return None;
                }
                if value.is_some_and(|at| at + 2 == text.len()) {
                    index += 1;
                }
            } else if text == "-" || (matches!(name, "env" | "sudo" | "doas") && assigns(text)) {
            } else if duration {
                duration = false;
            } else {
                name = base(text);
                args = &args[index..];
                break;
            }
        }
    }
    Some((name, args))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(command: &str) -> Option<(String, Vec<String>)> {
        let words: Vec<Word> = command
            .split_whitespace()
            .map(|text| Word {
                text: text.to_string(),
                literal: true,
                expands: false,
                assignment: false,
                split: false,
                glob: false,
                braced: false,
                expansions: Vec::new(),
                quoted: Vec::new(),
                only_quoted: false,
                single_quoted: false,
            })
            .collect();
        let (name, args) = unwrapped(&words[0].text, &words[1..])?;
        let args = args.iter().map(|word| word.text.clone()).collect();
        Some((name.to_string(), args))
    }

    #[test]
    fn a_path_and_wrappers_come_off() {
        for command in [
            "cp a b",
            "/bin/cp a b",
            "env cp a b",
            "env -i LC_ALL=C cp a b",
            "env -u HOME cp a b",
            "sudo -u root cp a b",
            "sudo -Eu root cp a b",
            "sudo -uroot cp a b",
            "env -uHOME cp a b",
            "sudo -E PATH=/bin cp a b",
            "nice -n 5 cp a b",
            "nice -n5 cp a b",
            "timeout 30 cp a b",
            "timeout -k 1 -s KILL 30 cp a b",
            "timeout --signal=KILL --preserve-status 30 cp a b",
            "command cp a b",
            "exec -a name cp a b",
            "stdbuf -oL -e0 cp a b",
            "nohup env /bin/cp a b",
            "busybox cp a b",
            "env -- cp a b",
        ] {
            let expected = Some(("cp".to_string(), vec!["a".to_string(), "b".to_string()]));
            assert_eq!(run(command), expected, "{command}");
        }
    }

    #[test]
    fn a_program_keeps_its_own_arguments() {
        let (name, args) = run("sudo apt-get install -y jq").unwrap();
        assert_eq!(name, "apt-get");
        assert_eq!(args, ["install", "-y", "jq"]);
        assert_eq!(run("env").unwrap().0, "env");
    }

    #[test]
    fn an_option_that_may_hide_the_program_is_refused() {
        for command in [
            "sudo --user root cp a b",
            "env -S cp a b",
            "env --split-string cp",
            "env --split-string=cp",
            "env --sp=cp",
            "env --chdir=a cp",
            "sudo -s cp",
            "sudo -E -i cp",
            "sudo --shell cp",
            "sudo --login cp",
            "sudo -D a cp",
            "timeout --signal KILL 30 cp a b",
        ] {
            assert_eq!(run(command), None, "{command}");
        }
    }
}
