//! Text another shell runs inside the step (a command substitution, `sh -c`'s), read with the
//! step's own grammar and state, so what it writes the step has written.

use super::lex::Word;
use super::{Parser, Refusal};
use crate::inputs::paths::Move;
use crate::inputs::paths::strict::why::Why;

impl Parser<'_> {
    /// Reads the commands of each command substitution in `words` (`$(cp a b)`, `` `sed -i …` ``)
    /// for what they write: they run as any command of the step does.
    pub(super) fn record_substituted<'a>(
        &mut self,
        words: impl Iterator<Item = &'a Word>,
        at: usize,
    ) -> Result<(), Refusal> {
        for word in words {
            for range in &word.expansions {
                let text = &word.text[range.clone()];
                let body = (text
                    .strip_prefix("$(")
                    .and_then(|rest| rest.strip_suffix(')')))
                .or_else(|| {
                    text.strip_prefix('`')
                        .and_then(|rest| rest.strip_suffix('`'))
                });
                if let Some(body) = body {
                    self.record_text(body, at)?;
                }
            }
        }
        Ok(())
    }

    /// Reads text another shell runs (`sh -c`'s, a command substitution's) with this grammar, as a
    /// script of its own that starts from the step's state: what the step wrote, its functions,
    /// whether something runs in the background. Every rule of the step applies to it, so a
    /// spelling the step refuses (`\\cp`, `c"p"`, a leading redirection, a function) is refused
    /// there too. What it writes, the step has written. A refusal there is the step's, at `at`.
    /// The functions it defines stay there: it runs in a subshell or another shell.
    pub(super) fn record_text(&mut self, script: &str, at: usize) -> Result<(), Refusal> {
        let tokens = super::lex::tokens(script, self.windows).map_err(|(why, _)| (why, at))?;
        let values = super::values::leading(&tokens, self.rules);
        let mut nested = super::Parser {
            tokens,
            index: 0,
            moves: Vec::new(),
            frames: Vec::new(),
            windows: self.windows,
            rules: self.rules,
            written: std::mem::take(&mut self.written),
            carried: std::mem::take(&mut self.carried),
            restored: self.restored,
            foreign: self.foreign,
            // After a change of directory a name no longer leads to the artifact (#579).
            artifacts: if self.moves.iter().any(|step| step.changes_directory()) {
                &[]
            } else {
                self.artifacts
            },
            // Absolute: a change of directory doesn't move them.
            fetched: self.fetched,
            tainted: std::mem::take(&mut self.tainted),
            outside: std::mem::take(&mut self.outside),
            listed: std::mem::take(&mut self.listed),
            climbs: Default::default(),
            values,
            links: std::mem::take(&mut self.links),
            made: std::mem::take(&mut self.made),
            unseen_write: self.unseen_write,
            unnamed_write: None,
            hooks: self.hooks,
            installs_hooks: false,
            functions: self.functions.clone(),
            function_scripts: self.function_scripts.clone(),
            path_values: std::mem::take(&mut self.path_values),
            background: self.background,
            exported: std::mem::take(&mut self.exported),
            printed: None,
            piped: None,
            seen_output: None,
            piped_seen: None,
            after_bar: false,
            opaque: self.opaque,
            checklist: None,
            piped_checklist: false,
            downloaded: None,
            piped_download: false,
            counters: Vec::new(),
            logs: Vec::new(),
            conditional: 0,
            pipe_feeds: false,
            packages: std::mem::take(&mut self.packages),
        };
        let read = nested.list().and_then(|()| {
            if nested.index < nested.tokens.len() {
                Err((Why::OutOfPlace, nested.at()))
            } else {
                Ok(())
            }
        });
        self.written = nested.written;
        self.tainted = nested.tainted;
        self.hooks |= nested.hooks;
        self.installs_hooks |= nested.installs_hooks;
        self.carried = nested.carried;
        self.outside = nested.outside;
        self.listed = nested.listed;
        self.packages = nested.packages;
        // A climb runs where the command holding the text runs, unless the text moves first.
        self.links = nested.links;
        self.made = nested.made;
        let climbs = nested.climbs.into_inner();
        let moves = nested.moves.iter().any(|step| {
            step.changes_directory() || matches!(step, Move::Lost(_) | Move::Unreadable(_))
        });
        if moves && !climbs.is_empty() && read.is_ok() {
            return Err((super::carried::climbs_why(&climbs), at));
        }
        let here = self.moves.len();
        (self.climbs.get_mut()).extend(climbs.into_iter().map(|(_, path)| (here, path)));
        self.unseen_write = nested.unseen_write;
        // Quoted where the text that holds it is.
        self.unnamed_write = self.unnamed_write.or(nested.unnamed_write.map(|_| at));
        self.path_values = nested.path_values;
        self.exported = nested.exported;
        self.background |= nested.background;
        self.opaque |= nested.opaque;
        read.map_err(|(why, _)| (why, at))
    }
}
