//! Which of the grammar's reasons an entry `strict_moves` gave holds, for the advice and notes
//! built from it.

use super::why::Why;

/// The grammar's reason that starts an entry `strict_moves` gave (`<reason> (`<line>`)`), if
/// any: the longest, as one reason's text can start another's.
fn refused(entry: &str) -> Option<Why> {
    Why::ALL
        .iter()
        .filter(|why| entry.starts_with(&format!("{} (`", why.text())))
        .max_by_key(|why| why.text().len())
        .copied()
}

/// The hint for an entry `strict_moves` gave, when a reason of the grammar's starts it.
pub(crate) fn refusal_hint(entry: &str) -> Option<&'static str> {
    refused(entry).map(Why::hint)
}

/// Whether an entry `strict_moves` gave is a write outside the project whose result can change
/// (#564): what it leaves, not which scripts it runs, is what cigen can't tell.
pub(crate) fn leaves_outside(entry: &str) -> bool {
    let outside = [
        Why::DownloadOutside,
        Why::EditOutside,
        Why::UnseenTarget,
        Why::UnseenContent,
    ];
    refused(entry).is_some_and(|why| outside.contains(&why))
}

/// Whether an entry `strict_moves` gave is a step refused only for what an earlier step left
/// behind: a write cigen couldn't name, a file that writes an environment file, or git hooks it
/// may have installed (#595). Its error names that earlier step, where `trust_inputs` goes.
pub(in crate::inputs) fn after_earlier_step(entry: &str) -> Option<EarlierStep> {
    match refused(entry)? {
        Why::AfterUnnamedStep => Some(EarlierStep::Unnamed),
        Why::AfterScriptEnv => Some(EarlierStep::EnvFile),
        Why::AfterHooksInstalled => Some(EarlierStep::Hooks),
        _ => None,
    }
}

/// What an earlier step left behind that refuses a later one ([`after_earlier_step`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::inputs) enum EarlierStep {
    /// A write to a file cigen can't name (`Carried::unnamed`)
    Unnamed,
    /// A file it named that writes `$GITHUB_ENV` or the like (`Carried::env_file`)
    EnvFile,
    /// Git hooks it may have installed (`Carried::hooks`)
    Hooks,
}
