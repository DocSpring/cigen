//! The steps after a vouched step cigen couldn't read (`steps::vouch`). The vouch turns that
//! step's refusal into a note, but the grammar stopped reading it at the refusal, so what the
//! rest of it wrote is unknown. A later step is read as if that step might have written any path
//! outside the project (`Carried::unknown`): one that names such a path, other than to read or
//! print it, is refused as one that runs a file an earlier step wrote. And when the vouched step
//! names a file that sets later steps' environment (`$GITHUB_ENV`, `$GITHUB_PATH`, `$BASH_ENV`,
//! a workflow command), every later step is refused (`Carried::unknown_env`): cigen can't tell
//! what runs in them. Each later step can be vouched for in turn.

mod settings;

use super::Parser;
use super::lex::{Redirect, Word};
use super::why::Why;
pub(in crate::inputs) use settings::writes_settings;

/// Whether the text of a step may change what later steps run through their environment.
pub(in crate::inputs) fn changes_later_steps(text: &str) -> bool {
    // `::set-env name=X::v` carries its parameters before the closing `::`, and GitHub matches
    // a command's name in any case.
    let lower = text.to_lowercase();
    super::env_files::mentions(text) || lower.contains("::add-path") || lower.contains("::set-env")
}

impl Parser<'_> {
    /// Whether `text` names a path outside the project (`/opt/x`, `~/x`, `$RUNNER_TEMP/x`, an
    /// option's value such as `--out=/tmp/x` or `-o/tmp/x`) after a vouched step cigen couldn't
    /// read, which may have written it. A device (`/dev/null`) is never one.
    pub(super) fn names_unknown(&self, text: &str) -> bool {
        if !self.vouched {
            return false;
        }
        text.split(|c: char| c.is_whitespace() || "=:,;&|<>()\"'`".contains(c))
            .filter_map(super::carried::path_text)
            .any(|part| {
                let part = part.trim_start_matches(['"', '\'']);
                let outside =
                    part.starts_with(['/', '~']) || (part.starts_with('$') && part.contains('/'));
                outside && !super::targets::device(part)
            })
    }

    /// Why a command that names a file an earlier step may have written is refused: after an
    /// unread vouched step, for a path outside the project, else as one the steps wrote.
    pub(super) fn written_why(&self, name: &str, words: &[Word], redirects: &[Redirect]) -> Why {
        let unknown = std::iter::once(name)
            .chain(words.iter().map(|word| word.text.as_str()))
            .chain(redirects.iter().map(|r| r.target.text.as_str()))
            .any(|text| self.names_unknown(text));
        if unknown {
            Why::AfterVouched
        } else {
            Why::RunsWritten
        }
    }
}
