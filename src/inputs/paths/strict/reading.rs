//! Reading one step's text: the parser set up from what earlier steps carried, and what it
//! carries on to later steps. A refusal stands, but what the rest of the step leaves is still
//! carried (`read_on`, #626).

use super::super::Rules;
use super::super::moves::Move;
use super::{Carried, Parser, Refusal, Why, numbered, read_on, values};

/// The moves of `text`, or the refusal that stops it, with `outside` carried in and out.
pub(super) fn read(
    text: &str,
    windows: bool,
    rules: &Rules,
    outside: &mut Carried,
) -> Result<Vec<Move>, Refusal> {
    let (tokens, single, counted) = read_on::tokens(text, windows, rules, outside)?;
    // A variable the step set to a literal reads as that literal (#802).
    let tokens = if windows {
        tokens
    } else {
        super::literals::substituted(tokens, text)
    };
    let values = values::leading(&tokens, rules);
    let mut parser = Parser {
        tokens,
        index: 0,
        moves: Vec::new(),
        frames: Vec::new(),
        windows,
        rules,
        written: Vec::new(),
        carried: outside.names.clone(),
        restored: &outside.restored,
        foreign: outside.foreign,
        artifacts: &outside.artifacts,
        fetched: &outside.fetched,
        tainted: Vec::new(),
        outside: Vec::new(),
        listed: Vec::new(),
        climbs: Default::default(),
        values,
        links: Vec::new(),
        made: Vec::new(),
        unseen_write: (outside.unnamed.then_some(Why::AfterUnnamedStep))
            .or(outside.env_file.then_some(Why::AfterScriptEnv)),
        unnamed_write: None,
        hooks: outside.hooks,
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
        opaque: outside.opaque,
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
    let mut refusal = single
        .or_else(|| parser.list().err())
        .or_else(|| (parser.index < parser.tokens.len()).then(|| (Why::OutOfPlace, parser.at())))
        .or_else(|| parser.uncounted(&counted));
    if refusal.is_some() {
        // A later run of what cigen never saw is the reason given (#626).
        let first = refusal;
        refusal = parser.read_on(single.is_none()).or(refusal);
        // A first refusal that's a download stays the reason (#926).
        if let (Some(first), Some(later)) = (first, refusal)
            && super::why::DOWNLOADS.contains(&first.0)
            && !super::why::DOWNLOADS.contains(&later.0)
        {
            refusal = Some(first);
        }
    }
    outside.listed.extend(parser.listed);
    outside.packages.extend(parser.packages);
    let tainted = parser.tainted;
    outside.climbs.extend(parser.climbs.into_inner());
    outside.links.extend(parser.links);
    outside.made.extend(parser.made);
    if let Some(at) = parser.unnamed_write {
        let line = numbered(text, at);
        if !outside.unnamed {
            outside.unnamed = true;
            outside.unnamed_line = Some(line.clone());
        }
        outside.left.unnamed = true;
        outside.left.unnamed_line.get_or_insert(line);
    }
    outside.hooks |= parser.hooks;
    outside.left.hooks |= parser.installs_hooks;
    outside.opaque |= parser.opaque;
    // A file written in the project is carried too: a later step that runs it (`sh out.sh`
    // after `curl … > out.sh`) runs what cigen didn't see (#500).
    for name in parser.outside.into_iter().chain(parser.written) {
        if !outside.names.contains(&name) {
            outside.names.push(name);
        }
    }
    let moves = parser.moves;
    // An archive tainted before or after a refusal is tainted for later steps (`read_on`).
    outside
        .artifacts
        .retain(|archive| !tainted.contains(archive));
    match refusal {
        Some(refusal) => Err(refusal),
        None => Ok(moves),
    }
}
