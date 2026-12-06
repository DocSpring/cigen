//! Files a step writes and then runs: a script built with `echo`, `printf` or `tee` (`echo "sh
//! tools/$S.sh" > gen.sh; sh gen.sh`) runs text cigen never sees. The grammar keeps the literal
//! targets of output redirections and `tee`, and refuses a later command that names one unless
//! it only reads or prints it.

use super::Parser;
use super::expansions;
use super::lex::{Redirect, Word};

/// The last part of a path, without a leading `./`.
fn file_name(text: &str) -> &str {
    text.rsplit('/').next().unwrap_or(text)
}

impl Parser<'_> {
    /// Keeps the files `redirects` write and, for `tee`, its arguments.
    pub(super) fn record_written(
        &mut self,
        name: Option<&str>,
        args: &[Word],
        redirects: &[Redirect],
    ) {
        let tee = (if name == Some("tee") { args } else { &[] })
            .iter()
            .filter(|word| !word.text.starts_with('-'));
        // `dd of=FILE` writes FILE.
        let dd = (if name == Some("dd") { args } else { &[] })
            .iter()
            .filter_map(|word| word.text.strip_prefix("of=").map(|text| (word, text)));
        let written = (redirects.iter().filter(|r| !r.reads).map(|r| &r.target))
            .chain(tee)
            .filter(|word| {
                !word.expands && !word.text.is_empty() && !word.text.starts_with("/dev/")
            })
            .map(|word| file_name(&word.text).to_string())
            .chain(
                dd.filter(|(word, _)| !word.expands)
                    .map(|(_, text)| file_name(text).to_string()),
            )
            .filter(|name| !name.is_empty() && !matches!(name.as_str(), "." | ".."));
        self.written.extend(written);
    }

    /// Whether the command `name` with `args` and `redirects` names a file the step wrote, other
    /// than to read or print it.
    pub(super) fn runs_written(&self, name: &str, args: &[Word], redirects: &[Redirect]) -> bool {
        if self.written.is_empty() || expansions::reads_without_running(name) {
            return false;
        }
        let names_one = |text: &str| {
            text.split(|c: char| c.is_whitespace() || ";&|<>()".contains(c))
                .any(|part| !part.is_empty() && self.written.iter().any(|w| w == file_name(part)))
        };
        std::iter::once(name)
            .chain(args.iter().map(|word| word.text.as_str()))
            .chain(
                redirects
                    .iter()
                    .filter(|r| r.reads)
                    .map(|r| r.target.text.as_str()),
            )
            .any(names_one)
    }
}
