//! A write while a command sent to the background may still run (`sh gen.sh & printf … >
//! gen.sh`).

use super::lex::{Redirect, Word};
use super::written::{harmless, runner_target};
use super::{Parser, Refusal};
use crate::inputs::paths::strict::why::Why;

impl Parser<'_> {
    /// Refuses a write, while a command sent to the background may still run, to anything but
    /// GitHub's files, a device and a log or report: the command may run what the step writes
    /// after it in the text (`sh gen.sh & printf … > gen.sh`).
    pub(super) fn check_background_write(
        &self,
        name: Option<&str>,
        args: &[Word],
        redirects: &[Redirect],
        at: usize,
    ) -> Result<(), Refusal> {
        if !self.background {
            return Ok(());
        }
        let tee = (if name == Some("tee") { args } else { &[] })
            .iter()
            .filter(|word| !word.text.starts_with('-'));
        let writes = redirects
            .iter()
            .filter(|r| r.writes && !r.target.text.is_empty())
            .map(|r| &r.target)
            .chain(tee)
            .any(|word| {
                let named = self.named(word, &word.text);
                !runner_target(word) && !named.is_some_and(|path| harmless(&path))
            });
        if writes {
            return Err((Why::BackgroundWrite, at));
        }
        Ok(())
    }
}
