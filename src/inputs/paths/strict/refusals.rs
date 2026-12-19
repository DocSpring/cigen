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

/// Whether an entry `strict_moves` gave is a write outside the project, or where cigen can't
/// tell, whose result can change (#564, #667): what it leaves, not which scripts it runs, is what
/// cigen can't tell.
pub(crate) fn leaves_outside(entry: &str) -> bool {
    refused(entry).is_some_and(|why| super::why::LEAVES_OUTSIDE.contains(&why))
}

/// What a remote action's `run:` text, for `sh` or `bash`, runs or installs from a server with no
/// pin the step holds (#926): a download piped into a shell or an interpreter, a download by a
/// program cigen doesn't model, or a package runner fetching the registry's current version. It's
/// the refusal's entry, with the line as cigen read it. Nothing else in the step counts: a remote action is trusted
/// to do the same at the same commit, so the step's other text, paths included, is left alone.
pub(crate) fn download_run(text: &str) -> Option<String> {
    // Only what a step downloads counts here, never where a path leads: a value cigen doesn't
    // see reads as a plain word, so a URL built from one (`curl …/${{ inputs.version }}/i.sh`,
    // `…/v${VERSION}/…`, `…/$(uname -m)/…`) leaves the pipe after it readable. The word is `0`,
    // an exact version: a version the caller gives (`uvx "ruff@${{ inputs.version }}"`) is the
    // caller's to pin, which the docs say.
    static UNSEEN: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r"\$\{\{.*?\}\}|\$\{[A-Za-z_][A-Za-z0-9_]*\}|\$[A-Za-z_][A-Za-z0-9_]*|\$[0-9]|\$\([^()`]*\)|`[^`]*`",
        )
        .expect("a valid regex")
    });
    let text = UNSEEN.replace_all(text, "0");
    let text = crate::inputs::paths::guard::normalize(&text, false);
    let rules = crate::inputs::paths::Rules::default();
    let moves = super::strict_moves_after(&text, false, &rules, &mut super::Carried::default());
    let refusal = match moves.as_slice() {
        [crate::inputs::paths::Move::Unreadable(entry)] => (refused(entry))
            .filter(|why| super::why::DOWNLOADS.contains(why))
            .map(|_| entry.clone()),
        _ => None,
    };
    // A download written to a file the step then runs (#937 review).
    refusal.or_else(|| {
        let (download, run) = super::fetched_runs::runs_fetched(&text)?;
        Some(format!(
            "{} (`{download}`, then `{run}`)",
            super::why::Why::DownloadRuns.text()
        ))
    })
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
