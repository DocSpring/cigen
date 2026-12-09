//! What a step leaves its job's later steps besides names outside the project (#500): the name
//! of each file a copy, download or extraction may write in the project, which a later step may
//! not run, and whether one wrote a file cigen can't name, after which a later step may run
//! nothing (`Carried::unnamed`).

use super::super::Parser;
use super::super::lex::Word;

impl Parser<'_> {
    /// Notes what the writer `name` with `args` leaves later steps: the names it may write, and
    /// whether one is a file cigen can't name (`curl -o "$OUT"`), after which they may run nothing.
    pub(in crate::inputs::paths::strict) fn carry_writer(&mut self, name: &str, args: &[Word]) {
        self.note_written_args(args);
        self.unnamed_write |= writes_to(name, args).into_iter().any(|(word, text)| {
            !super::super::written::runner_target(word) && self.named(word, text).is_none()
        });
    }

    /// Notes the name each argument of a copy, download or extraction may write (`curl -o
    /// gen.sh`, `cp x.sh tools/`, `--output=gen.sh`): a later step that runs one runs what cigen
    /// didn't see. A URL names no file here.
    fn note_written_args(&mut self, args: &[Word]) {
        for word in args {
            let text = word.text.trim_matches(['"', '\'']);
            let text = match text.split_once('=') {
                Some((option, value)) if option.starts_with("--") => value,
                _ if text.starts_with('-') => continue,
                _ => text,
            };
            if text.contains("://") {
                continue;
            }
            let name = text.rsplit('/').find(|part| !part.is_empty()).unwrap_or("");
            if !name.is_empty()
                && !matches!(name, "." | "..")
                && !self.written.iter().any(|known| known == name)
            {
                self.written.push(name.to_string());
            }
        }
    }
}

/// The files a writer `name` with `args` writes: a download's output option's value (`curl -o
/// F`, `-oF`, `--output=F`; wget's `-O`), or a copy's or extraction's path arguments.
fn writes_to<'a>(name: &str, args: &'a [Word]) -> Vec<(&'a Word, &'a str)> {
    let (long, short) = match name {
        "curl" => ("--output", 'o'),
        "wget" => ("--output-document", 'O'),
        _ => return super::targets::paths(name, args),
    };
    let mut found = Vec::new();
    for (index, word) in args.iter().enumerate() {
        let text = word.text.as_str();
        let next = args.get(index + 1).map(|next| (next, next.text.as_str()));
        if text == long {
            found.extend(next);
        } else if let Some(value) = text
            .strip_prefix(long)
            .and_then(|rest| rest.strip_prefix('='))
        {
            found.push((word, value));
        } else if let Some(letters) = text.strip_prefix('-').filter(|rest| !rest.starts_with('-')) {
            match letters.find(short) {
                Some(at) if at + 1 == letters.len() => found.extend(next),
                Some(at) => found.push((word, &letters[at + 1..])),
                None => {}
            }
        }
    }
    found
}
