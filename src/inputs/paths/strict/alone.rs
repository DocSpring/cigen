//! A refused command's own writes (#626 review). A writer refused for what came before it in the
//! step (`curl -o a.sh && curl -o b.sh`: the second comes after a download) still writes, so
//! [`Parser::read_on`] reads the command alone, as the first of a step, for its writes and links
//! only. The step stays refused, and the moves read here are thrown away.

use super::Parser;
use super::lex::Kind;

impl Parser<'_> {
    /// Reads the simple command around where the parser stands alone, from a clean state, and
    /// adds what it writes, links and leaves to the step's.
    pub(super) fn record_alone(&mut self) {
        let Some((start, end)) = self.command_around(self.index) else {
            return;
        };
        let mut alone = Parser {
            tokens: self.tokens[start..end].to_vec(),
            index: 0,
            moves: Vec::new(),
            frames: Vec::new(),
            windows: self.windows,
            rules: self.rules,
            written: Vec::new(),
            carried: Vec::new(),
            restored: self.restored,
            foreign: self.foreign,
            artifacts: &[],
            fetched: self.fetched,
            tainted: std::mem::take(&mut self.tainted),
            outside: std::mem::take(&mut self.outside),
            listed: Vec::new(),
            climbs: Default::default(),
            values: self.values.clone(),
            links: std::mem::take(&mut self.links),
            made: std::mem::take(&mut self.made),
            unseen_write: None,
            unnamed_write: None,
            hooks: false,
            installs_hooks: false,
            functions: Vec::new(),
            function_scripts: Vec::new(),
            path_values: Vec::new(),
            background: false,
            exported: Vec::new(),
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
            packages: Vec::new(),
        };
        let _ = alone.list();
        self.written.extend(alone.written);
        self.tainted = alone.tainted;
        self.outside = alone.outside;
        self.links = alone.links;
        self.made = alone.made;
        self.installs_hooks |= alone.installs_hooks;
        self.hooks |= alone.installs_hooks;
        // A program whose writes cigen doesn't model may have written into the project (#602).
        self.opaque |= alone.opaque;
        if self.unnamed_write.is_none() {
            // Its tokens hold their places in the step's text.
            self.unnamed_write = alone.unnamed_write;
        }
    }

    /// The tokens of the simple command holding token `index` (or ending just before it, when
    /// it's a separator), between the separators around it.
    fn command_around(&self, index: usize) -> Option<(usize, usize)> {
        let len = self.tokens.len();
        if len == 0 {
            return None;
        }
        let mut at = index.min(len - 1);
        if separates(&self.tokens[at].kind) {
            at = at.checked_sub(1)?;
        }
        if separates(&self.tokens[at].kind) {
            return None;
        }
        let start = (0..at)
            .rev()
            .find(|&i| separates(&self.tokens[i].kind))
            .map_or(0, |i| i + 1);
        let end = (at..len)
            .find(|&i| separates(&self.tokens[i].kind))
            .unwrap_or(len);
        Some((start, end))
    }
}

/// Whether a token ends one simple command and starts another: an operator, a newline, or a
/// keyword that opens or closes a construct.
pub(super) fn separates(kind: &Kind) -> bool {
    match kind {
        Kind::Op(op) => matches!(
            *op,
            ";" | ";;" | "&&" | "||" | "|" | "&" | "(" | ")" | "!" | "{" | "}"
        ),
        Kind::Newline => true,
        Kind::Word(word) => matches!(
            word.text.as_str(),
            "then" | "do" | "else" | "elif" | "fi" | "done" | "esac" | "if" | "while" | "until"
        ),
        Kind::Redirect(_) => false,
    }
}
