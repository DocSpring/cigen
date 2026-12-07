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
    "--login",
    "--fork",
    "--wait",
];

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
    written(name, args).map(|(_, name, args)| (name, args))
}

/// [`unwrapped`], with the program's word as written (`bin/rails`, `/usr/bin/yarn`).
pub(super) fn written<'a>(
    name: &'a str,
    args: &'a [Word],
) -> Option<(&'a str, &'a str, &'a [Word])> {
    let mut written = name;
    let mut name = base(name);
    let mut args = args;
    while let Some((_, values)) = WRAPPERS.iter().find(|(wrapper, _)| *wrapper == name) {
        // `timeout` takes how long before its command.
        let mut duration = name == "timeout";
        let mut options = true;
        let mut index = 0;
        loop {
            let Some(word) = args.get(index) else {
                return Some((written, name, &[]));
            };
            let text = word.text.as_str();
            index += 1;
            if options && text == "--" {
                options = false;
            } else if options && text.starts_with("--") {
                if !text.contains('=') && !SWITCHES.contains(&text) {
                    return None;
                }
            } else if options && text.starts_with('-') && text.len() > 1 {
                if name == "env" && text.contains('S') {
                    return None;
                }
                // The first option that takes a value has it in the rest of the cluster, or in
                // the next word.
                let value = text[1..].find(|c| values.contains(c));
                if value.is_some_and(|at| at + 2 == text.len()) {
                    index += 1;
                }
            } else if text == "-" || (matches!(name, "env" | "sudo" | "doas") && assigns(text)) {
            } else if duration {
                duration = false;
            } else {
                written = text;
                name = base(text);
                args = &args[index..];
                break;
            }
        }
    }
    Some((written, name, args))
}

/// Tools that run the program named after them: `bundle exec rubocop`, `npx eslint`, `uv run
/// pytest`. The second word, where there is one, must follow the first.
const RUNNERS: &[(&str, Option<&str>)] = &[
    ("bundle", Some("exec")),
    ("npx", None),
    ("pnpx", None),
    ("bunx", None),
    ("uvx", None),
    ("pnpm", Some("exec")),
    ("pnpm", Some("dlx")),
    ("yarn", Some("exec")),
    ("yarn", Some("dlx")),
    ("npm", Some("exec")),
    ("uv", Some("run")),
    ("poetry", Some("run")),
    ("pipenv", Some("run")),
    ("mise", Some("exec")),
    ("mise", Some("x")),
];

/// Each command a command line runs, as its program and arguments, for the question "which
/// tools does this step run": the program [`written`] gives (kept as written unless it's in a
/// system directory, so `bin/rails` is a project script and not the `rails` on `PATH`), and
/// after one of [`RUNNERS`] the command it runs, found the same way.
pub(super) fn commands(name: &str, args: &[Word]) -> Vec<Vec<String>> {
    let Some((word, name, args)) = written(name, args) else {
        return vec![vec![name.to_string()]];
    };
    let system = ["/usr/bin/", "/bin/", "/usr/sbin/", "/sbin/"]
        .iter()
        .any(|prefix| word.strip_prefix(prefix) == Some(name));
    let program = if word.contains('/') && !system {
        word
    } else {
        name
    };
    let mut command = vec![program.to_string()];
    command.extend(args.iter().map(|word| word.text.clone()));
    let mut found = vec![command];
    let second = args.first().map(|word| word.text.as_str());
    let runner = RUNNERS
        .iter()
        .find(|(tool, then)| *tool == name && then.is_none_or(|then| Some(then) == second));
    if let Some((_, then)) = runner {
        let rest = &args[usize::from(then.is_some()).min(args.len())..];
        // Past the runner's own options (`npx --yes eslint`, `uv run --frozen pytest`, `--`).
        let at = rest.iter().position(|word| !word.text.starts_with('-'));
        match at {
            Some(at) => found.extend(commands(&rest[at].text, &rest[at + 1..])),
            // A runner with nothing cigen can name after it runs something all the same.
            None => found.push(vec![format!("{name} …")]),
        }
    }
    found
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
                expansions: Vec::new(),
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
            "timeout --signal KILL 30 cp a b",
        ] {
            assert_eq!(run(command), None, "{command}");
        }
    }
}
