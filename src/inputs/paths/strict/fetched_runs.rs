//! A download a step writes to a file, then runs (#937 review): `curl -o install.sh … && sh
//! install.sh`, `wget -O x.sh …; bash x.sh`, `curl -o tool …; chmod +x tool; ./tool`. Only the
//! soft check of a remote action's steps asks this (`refusals::download_run`): a job's own step
//! that does it is refused already, for running a file it wrote or for a download outside the
//! project. The file must be run by the same name the download gave it; anything this scan
//! can't follow is left unread.

use super::lex::{Kind, Token, Word};

/// The download and the command that runs its file, as written, if the step does both.
pub(super) fn runs_fetched(text: &str) -> Option<(String, String)> {
    let tokens = super::lex::tokens(text, false).ok()?;
    let mut fetched: Vec<(String, std::ops::Range<usize>)> = Vec::new();
    for command in commands(&tokens) {
        let words: Vec<&Word> = (command.iter())
            .filter_map(|token| match &token.kind {
                Kind::Word(word) => Some(word),
                _ => None,
            })
            .collect();
        let span = command.first()?.at..end(text, command.last()?);
        if let Some(file) = run_file(&words)
            && let Some((_, download)) = fetched.iter().find(|(name, _)| *name == file)
        {
            return Some((text[download.clone()].to_string(), text[span].to_string()));
        }
        for file in written(&words, &command) {
            fetched.push((file, span.clone()));
        }
    }
    None
}

/// The commands of `tokens`, split at every operator and line break.
fn commands(tokens: &[Token]) -> Vec<Vec<&Token>> {
    let mut commands = vec![Vec::new()];
    for token in tokens {
        match token.kind {
            Kind::Op(_) | Kind::Newline => commands.push(Vec::new()),
            _ => commands.last_mut().expect("one at least").push(token),
        }
    }
    commands.retain(|command| !command.is_empty());
    commands
}

/// Where the command holding `token` ends, for showing it: the next separator or line break.
fn end(text: &str, token: &Token) -> usize {
    (text[token.at..].find(['\n', ';', '&', '|'])).map_or(text.len(), |offset| token.at + offset)
}

/// `name` without a leading `./`.
fn plain(name: &str) -> String {
    name.strip_prefix("./").unwrap_or(name).to_string()
}

/// The program `words` run and its arguments, past assignments and `sudo` or `env`.
fn program<'w>(words: &'w [&'w Word]) -> Option<(&'w Word, &'w [&'w Word])> {
    let mut at = 0;
    while let Some(word) = words.get(at) {
        let wrapper = word.literal && matches!(word.text.as_str(), "sudo" | "env");
        let option = at > 0 && word.text.starts_with('-');
        if !(word.assignment || wrapper || option) {
            return Some((word, &words[at + 1..]));
        }
        at += 1;
    }
    None
}

/// The files a `curl` or `wget` command writes what it downloads to, by name.
fn written(words: &[&Word], command: &[&Token]) -> Vec<String> {
    let Some((program, args)) = program(words) else {
        return Vec::new();
    };
    let name = program.text.rsplit('/').next().unwrap_or_default();
    let (short, long) = match name {
        "curl" => ('o', "--output"),
        "wget" => ('O', "--output-document"),
        _ => return Vec::new(),
    };
    let mut files = Vec::new();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let text = arg.text.as_str();
        if text == long {
            files.extend(args.next().map(|file| plain(&file.text)));
        } else if let Some(file) = text
            .strip_prefix(long)
            .and_then(|rest| rest.strip_prefix('='))
        {
            files.push(plain(file));
        } else if let Some(letters) = text.strip_prefix('-').filter(|rest| !rest.starts_with('-'))
            && let Some(at) = letters.find(short)
        {
            // In a cluster of short options (`-fsSLo tool`), the rest after it, or the next word.
            match &letters[at + 1..] {
                "" => files.extend(args.next().map(|file| plain(&file.text))),
                rest => files.push(plain(rest)),
            }
        }
    }
    // What it prints, sent to a file (`curl -fsSL … > install.sh`).
    for token in command {
        if let Kind::Redirect(redirect) = &token.kind
            && redirect.stdout
            && redirect.writes
        {
            files.push(plain(&redirect.target.text));
        }
    }
    files.retain(|file| file != "-" && !file.is_empty());
    files
}

/// The file `words` run: the script a shell, an interpreter, `source` or `.` is given, or the
/// program itself when it's named by a path (`./tool`, `bin/tool`).
fn run_file(words: &[&Word]) -> Option<String> {
    let (program, args) = program(words)?;
    let name = program.text.rsplit('/').next().unwrap_or_default();
    if super::piped::RUN_TEXT.contains(&name) || matches!(name, "source" | ".") {
        let script = args.iter().find(|arg| !arg.text.starts_with('-'))?;
        return Some(plain(&script.text));
    }
    program.text.contains('/').then(|| plain(&program.text))
}
