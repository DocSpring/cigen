//! A step's text cut into commands with its quoting read (#925): nothing inside quotes or a
//! parameter expansion (`"a:${H}"`) ends a command, and each command substitution (`$( )` or
//! backticks, inside double quotes too) is read as commands of its own. The substitution stands
//! as one word (`x`) in the command around it.

/// The commands of `text`, or None when its quoting doesn't balance.
pub(super) fn commands(text: &str) -> Option<Vec<String>> {
    let chars: Vec<char> = text.chars().collect();
    let mut reader = Reader {
        chars: &chars,
        at: 0,
        out: Vec::new(),
    };
    reader.commands(None)?;
    Some(reader.out)
}

struct Reader<'a> {
    chars: &'a [char],
    at: usize,
    out: Vec<String>,
}

impl Reader<'_> {
    fn next(&mut self) -> Option<char> {
        let c = self.chars.get(self.at).copied();
        self.at += 1;
        c
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    /// Reads commands up to `close` (`)` of a `$(`, or a backtick) outside quotes, or to the
    /// end of the text without one. None when the text ends inside a quote or before `close`.
    fn commands(&mut self, close: Option<char>) -> Option<()> {
        let mut current = String::new();
        // `(` a subshell opened in this substitution: its `)` ends no substitution.
        let mut depth = 0usize;
        while let Some(c) = self.next() {
            match c {
                c if Some(c) == close && (c == '`' || depth == 0) => {
                    self.out.push(current);
                    return Some(());
                }
                '\\' => {
                    current.push(c);
                    current.extend(self.next());
                }
                '\'' => {
                    current.push(c);
                    loop {
                        let inside = self.next()?;
                        current.push(inside);
                        if inside == '\'' {
                            break;
                        }
                    }
                }
                '"' => {
                    current.push(c);
                    self.double_quoted(&mut current)?;
                }
                '$' if self.peek() == Some('(') => {
                    self.at += 1;
                    self.commands(Some(')'))?;
                    current.push('x');
                }
                '$' if self.peek() == Some('{') => {
                    self.at += 1;
                    self.expansion()?;
                    current.push('x');
                }
                '`' => {
                    self.commands(Some('`'))?;
                    current.push('x');
                }
                '&' if self.redirects() => current.push(c),
                '\n' | ';' | '&' | '|' | '(' | ')' | '{' | '}' => {
                    match c {
                        '(' => depth += 1,
                        ')' => depth = depth.saturating_sub(1),
                        _ => {}
                    }
                    self.out.push(std::mem::take(&mut current));
                }
                c => current.push(c),
            }
        }
        if close.is_some() {
            return None;
        }
        self.out.push(current);
        Some(())
    }

    /// Reads a double-quoted string after its `"` into `current`, its substitutions as commands.
    fn double_quoted(&mut self, current: &mut String) -> Option<()> {
        loop {
            match self.next()? {
                '"' => {
                    current.push('"');
                    return Some(());
                }
                '\\' => {
                    current.push('\\');
                    current.extend(self.next());
                }
                '$' if self.peek() == Some('(') => {
                    self.at += 1;
                    self.commands(Some(')'))?;
                    current.push('x');
                }
                '$' if self.peek() == Some('{') => {
                    self.at += 1;
                    self.expansion()?;
                    current.push('x');
                }
                '`' => {
                    self.commands(Some('`'))?;
                    current.push('x');
                }
                inside => current.push(inside),
            }
        }
    }

    /// Reads a parameter expansion after its `${`, to its `}`: the substitutions in it (`${A:-$(x)}`)
    /// are read as commands. None when it never closes.
    fn expansion(&mut self) -> Option<()> {
        let mut depth = 0usize;
        loop {
            match self.next()? {
                '}' if depth == 0 => return Some(()),
                '}' => depth -= 1,
                '{' => depth += 1,
                '\\' => {
                    self.next();
                }
                '$' if self.peek() == Some('(') => {
                    self.at += 1;
                    self.commands(Some(')'))?;
                }
                '`' => self.commands(Some('`'))?,
                '"' => {
                    let mut ignored = String::new();
                    self.double_quoted(&mut ignored)?;
                }
                '\'' => while self.next()? != '\'' {},
                _ => {}
            }
        }
    }

    /// Whether the `&` just read belongs to a redirection (`2>&1`, `&>log`).
    fn redirects(&self) -> bool {
        let before = self.at.checked_sub(2).and_then(|at| self.chars.get(at));
        matches!(before, Some('<' | '>')) || self.peek() == Some('>')
    }
}

#[cfg(test)]
mod tests {
    use super::commands;

    fn split(text: &str) -> Vec<String> {
        (commands(text).unwrap().into_iter())
            .map(|command| command.trim().to_string())
            .filter(|command| !command.is_empty())
            .collect()
    }

    #[test]
    fn quotes_and_expansions_end_no_command() {
        assert_eq!(
            split("docker build -t \"a:${H}\" .\ndocker run \"a:${H}\""),
            ["docker build -t \"a:x\" .", "docker run \"a:x\""]
        );
        assert_eq!(split("echo \"a;b\" x; y"), ["echo \"a;b\" x", "y"]);
        assert_eq!(split("echo 'a|b' && c 2>&1"), ["echo 'a|b'", "c 2>&1"]);
    }

    #[test]
    fn a_substitution_is_read_as_commands_of_its_own() {
        assert_eq!(
            split("echo \"$(. ./env.sh; echo x)\" done"),
            [". ./env.sh", "echo x", "echo \"x\" done"]
        );
        assert_eq!(
            split("X=\"${A:-$(source env.sh)}\""),
            ["source env.sh", "X=\"x\""]
        );
        assert_eq!(split("a `. env.sh` b"), [". env.sh", "a x b"]);
        assert_eq!(
            split("x=$( (cd a; . env.sh) )"),
            ["cd a", ". env.sh", "x=x"]
        );
    }

    #[test]
    fn unbalanced_quoting_is_none() {
        for text in ["echo \"a", "echo 'a", "echo $(a", "echo ${a", "echo `a"] {
            assert_eq!(commands(text), None, "{text}");
        }
    }
}
