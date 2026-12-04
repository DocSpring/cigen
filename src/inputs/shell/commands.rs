//! What one command runs: a family's command (and the commands its runners run), a shell, a
//! `cd`, a sourced script, a neutral command (and the commands hidden in its arguments), or
//! something cigen can't see into.
use super::arguments::{Arguments, family_arguments, neutral_arguments};
use super::words::{NEUTRAL, SHELLS};
use super::{Reader, family_of_command};

impl Reader<'_> {
    pub(super) fn command(&mut self, word: &str, args: &[String], origin: &str) {
        if word.starts_with('$') {
            return self.opaque(format!("a command from a variable (`{word}`) in {origin}"));
        }
        if let Some(family) = family_of_command(word) {
            // The family itself is counted by the scan of every word.
            match &self.cwd {
                Some(dir) => {
                    self.dirs.insert((family.name, dir.clone()));
                }
                None => {
                    return self.opaque(format!(
                        "`{word}` in {origin}, run after a `cd` cigen can't follow, so it can't \
                         tell which pins and lockfiles it reads"
                    ));
                }
            }
            return self.arguments(family_arguments(word, args), word, origin);
        }
        if SHELLS.contains(&word) {
            return self.shell(word, args, origin);
        }
        match word {
            "cd" if self.unsure_of_cd => {
                // In a subshell or a function, a `cd` may or may not carry on.
                self.cwd = None;
                return;
            }
            "cd" => return self.change_directory(args),
            "pushd" | "popd" => {
                self.cwd = None;
                return;
            }
            "source" | "." => {
                return match args.first() {
                    Some(file) => self.file(file, origin, false),
                    None => self.opaque(format!("`{word}` without a file in {origin}")),
                };
            }
            _ => {}
        }
        if NEUTRAL.contains(&word) {
            return self.arguments(neutral_arguments(word, args), word, origin);
        }
        // A bare word runs from `PATH`, even when a file of that name is in the directory.
        if word.contains('/') {
            return self.file(word, origin, true);
        }
        self.opaque(format!("`{word}` in {origin}, which cigen can't see into"));
    }

    fn arguments(&mut self, arguments: Arguments, word: &str, origin: &str) {
        match arguments {
            Arguments::Plain => {}
            Arguments::Run(commands) => {
                for command in commands {
                    match command.split_first() {
                        Some((first, rest)) => self.command(first, rest, origin),
                        None => self.opaque(format!(
                            "`{word}` in {origin}, running a command cigen can't find"
                        )),
                    }
                }
            }
            Arguments::Opaque(why) => self.opaque(format!("`{word}` {why} in {origin}")),
        }
    }

    /// `sh script.sh` reads the script; `sh -c`, `bash -lc` and a shell reading its input run
    /// text cigen doesn't have.
    fn shell(&mut self, shell: &str, args: &[String], origin: &str) {
        let mut index = 0;
        while index < args.len() {
            let arg = args[index].as_str();
            if arg == "-c" || (is_short_flags(arg) && arg.contains(['c', 's'])) {
                return self.opaque(format!("`{shell} {arg}` in {origin}"));
            }
            match arg {
                "-o" | "+o" | "-O" | "+O" => index += 2,
                "--rcfile" | "--init-file" => {
                    return self.opaque(format!("`{shell} {arg}` in {origin}"));
                }
                _ if arg.starts_with(['-', '+']) => index += 1,
                file => return self.file(file, origin, true),
            }
        }
        self.opaque(format!("`{shell}` reading its input in {origin}"))
    }
}

/// `-eu`, `-lc`: single-letter flags run together.
fn is_short_flags(arg: &str) -> bool {
    arg.len() > 1 && arg.starts_with('-') && !arg.starts_with("--")
}
