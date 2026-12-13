//! The poms one read of a project parses, each once. A project's root pom lists every module, and
//! every module's groupId, artifactId and parent poms come from following its chain of parents:
//! read afresh for each module, the same parents were parsed again for every module below them
//! (Keycloak: 183 poms, each chain about four deep). [`Poms`] parses each file the first time it's
//! asked for, and the project as a whole is read once per snapshot ([`super::pom::project`]).
use super::read::{Pom, parse};
use anyhow::Result;
use std::collections::BTreeMap;
use std::path::Path;
use std::rc::Rc;

/// A pom's text read and parsed: `None` when the checkout has no such file, else the parse.
type Parsed = Option<Rc<std::result::Result<Pom, String>>>;

pub(super) struct Poms<'a> {
    pub root: &'a Path,
    parsed: BTreeMap<String, Parsed>,
}

impl<'a> Poms<'a> {
    pub fn new(root: &'a Path) -> Self {
        Self {
            root,
            parsed: BTreeMap::new(),
        }
    }

    /// The pom in `file` (relative to the root): `None` when the checkout has no such file, an
    /// error message when it isn't a pom cigen can read. Reads and parses it the first time only.
    pub fn get(&mut self, file: &str) -> Result<Parsed> {
        if let Some(parsed) = self.parsed.get(file) {
            return Ok(parsed.clone());
        }
        let parsed = crate::tree::read_to_string(self.root, Path::new(file))?
            .map(|text| Rc::new(parse(&text).map_err(|error| error.to_string())));
        self.parsed.insert(file.to_string(), parsed.clone());
        Ok(parsed)
    }
}
