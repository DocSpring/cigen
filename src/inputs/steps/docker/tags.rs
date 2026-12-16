//! `docker tag <src> <dst>` (#831): a container started from `dst` runs `src`'s image under a
//! local name. A run of `dst` is hashed as a run of `src`, so `src`'s digest (or the build that
//! made it) covers it, and the registry's `dst` isn't looked up.
//!
//! Only a tag that surely ran before the run counts, by `runs::Order`'s rule for builds. A tag
//! that may not have run first (after `||`, in an `if`, in a step with `if:`, in `$( )`) leaves
//! the run reading either image: both `dst` and `src` are looked up.

use std::collections::{BTreeMap, BTreeSet};

use super::runs::{RunImage, is_literal, same_image};

/// The `src` and `dst` of a `tag` command, wherever `docker`, `podman` or `nerdctl` stands in it
/// (after `sudo`, `env` and the like), as written.
pub(super) fn tag_in(words: &[&str]) -> Option<(String, String)> {
    for (index, word) in words.iter().enumerate() {
        let program = word.rsplit('/').next().unwrap_or(word);
        if !super::globals::is_tool(program) {
            continue;
        }
        let Ok(args) = super::globals::after_globals(program, &words[index + 1..]) else {
            continue;
        };
        if let ["tag", src, dst] | ["image", "tag", src, dst] = args {
            return Some((src.to_string(), dst.to_string()));
        }
    }
    None
}

/// `reference` as one name for the image ([`same_image`]); one made of command inputs
/// (`command_values`) as written, marks and all, since cigen can't put it in Docker's terms.
fn key(reference: &str) -> Option<String> {
    match reference.contains(super::command_values::MARK) {
        true => Some(reference.to_string()),
        false => same_image(reference),
    }
}

/// Where each local name came from, as `ImageRef` reads it (`same_image`).
#[derive(Debug, Default, Clone)]
pub(in crate::inputs::steps) struct Tags {
    /// Names a tag that surely ran first made: each with its `src`, as written.
    pub sure: BTreeMap<String, String>,
    /// Names a tag that may have run made: each with every `src` it may hold.
    pub maybe: BTreeMap<String, BTreeSet<String>>,
}

impl Tags {
    /// Records `tag src dst`; `sure` when it surely ran before what follows.
    pub fn record(&mut self, src: &str, dst: &str, sure: bool, built: &mut BTreeSet<String>) {
        if !is_literal(dst) {
            return;
        }
        let Some(key) = key(dst) else {
            return;
        };
        if sure {
            // The tag replaces whatever held the name: a build's image or an earlier tag.
            built.remove(&key);
            self.maybe.remove(&key);
            self.sure.insert(key, src.to_string());
        } else {
            (self.maybe.entry(key)).or_default().insert(src.to_string());
        }
    }

    /// The images a run of `reference` may start, following tags: a name a build made
    /// (`built`) adds none, a sure tag gives its `src` in place of the name, and a maybe tag adds
    /// its `src` beside it.
    pub fn resolve(&self, reference: &str, built: &dyn Fn(&str) -> bool) -> Vec<RunImage> {
        let mut found = Vec::new();
        let mut pending = vec![reference.to_string()];
        let mut seen = BTreeSet::new();
        while let Some(reference) = pending.pop() {
            let Some(key) = is_literal(&reference).then(|| key(&reference)).flatten() else {
                // A digest is the image itself; one cigen can't see goes to `run_image`.
                found.push(RunImage::Reference(reference));
                continue;
            };
            if !seen.insert(key.clone()) || built(&key) {
                continue;
            }
            if let Some(src) = self.sure.get(&key) {
                pending.push(src.clone());
                continue;
            }
            pending.extend(self.maybe.get(&key).into_iter().flatten().cloned());
            found.push(RunImage::Reference(reference));
        }
        found
    }

    /// These tags, each counted only as one that may have run.
    pub fn all_maybe(&self) -> Self {
        let mut maybe = self.maybe.clone();
        for (key, src) in &self.sure {
            maybe.entry(key.clone()).or_default().insert(src.clone());
        }
        Self {
            sure: BTreeMap::new(),
            maybe,
        }
    }
}
