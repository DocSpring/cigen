//! Reading one step's text: the parser set up from what earlier steps carried, and what it
//! carries on to later steps.

use super::super::Rules;
use super::super::moves::Move;
use super::{Carried, Parser, Refusal, Why, lex, values, windows};

/// The moves of `text`, or the refusal that stops it, with `outside` carried in and out.
pub(super) fn read(
    text: &str,
    windows: bool,
    rules: &Rules,
    outside: &mut Carried,
) -> Result<Vec<Move>, Refusal> {
    if outside.unknown_env {
        return Err((Why::AfterVouchedEnv, 0));
    }
    let tokens = lex::tokens(text, windows)?;
    if windows {
        windows::single_plain_command(&tokens)?;
    }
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
        vouched: outside.unknown,
        restored: &outside.restored,
        artifacts: &outside.artifacts,
        tainted: Vec::new(),
        outside: Vec::new(),
        listed: Vec::new(),
        climbs: Default::default(),
        values,
        links: Vec::new(),
        made: Vec::new(),
        unseen_write: (outside.vouched_write.then_some(Why::AfterVouchedWrite))
            .or(outside.unnamed.then_some(Why::AfterUnnamedStep))
            .or(outside.env_file.then_some(Why::AfterScriptEnv)),
        unnamed_write: false,
        hooks: outside.hooks,
        functions: Vec::new(),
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
    };
    parser.list()?;
    if parser.index < parser.tokens.len() {
        return Err((Why::OutOfPlace, parser.at()));
    }
    outside.listed.extend(parser.listed);
    let tainted = parser.tainted;
    outside.climbs.extend(parser.climbs.into_inner());
    outside.links.extend(parser.links);
    outside.made.extend(parser.made);
    outside.unnamed |= parser.unnamed_write;
    outside.hooks |= parser.hooks;
    outside.opaque |= parser.opaque;
    // A file written in the project is carried too: a later step that runs it (`sh out.sh`
    // after `curl … > out.sh`) runs what cigen didn't see (#500).
    for name in parser.outside.into_iter().chain(parser.written) {
        if !outside.names.contains(&name) {
            outside.names.push(name);
        }
    }
    let moves = parser.moves;
    outside
        .artifacts
        .retain(|archive| !tainted.contains(archive));
    Ok(moves)
}
