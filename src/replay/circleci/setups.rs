//! The configs as generated, one generation per config that loads differently.

use super::*;

/// A config as generated: the setup lines and the files, in the directory `cigen generate`
/// wrote them to.
pub(super) struct Setup {
    pub(super) config: CigenConfig,
    pub(super) lines: SetupLines,
    pub(super) dir: PathBuf,
}

impl Setup {
    pub(super) fn main(&self) -> PathBuf {
        self.dir.join(".circleci").join("main.yml")
    }
    pub(super) fn ungated(&self) -> PathBuf {
        self.dir.join(".circleci").join("ungated.yml")
    }
}

pub(super) type SetupCell = Arc<OnceLock<Result<Arc<Setup>, String>>>;

/// One generation per config that loads differently. A worker waits for one another worker is
/// generating.
pub(super) struct Setups {
    pub(super) dir: PathBuf,
    pub(super) entries: Mutex<Vec<(CigenConfig, SetupCell)>>,
}

impl Setups {
    pub(super) fn get(
        &self,
        commands: &dyn CircleciCommands,
        config: &CigenConfig,
        path: &Path,
        root: &Path,
    ) -> Result<Arc<Setup>, String> {
        let cell = {
            let mut entries = self.entries.lock().expect("not poisoned");
            match entries.iter().find(|(loaded, _)| loaded == config) {
                Some((_, cell)) => Arc::clone(cell),
                None => {
                    let cell = SetupCell::default();
                    entries.push((config.clone(), Arc::clone(&cell)));
                    cell
                }
            }
        };
        cell.get_or_init(|| {
            let index = self.entries.lock().expect("not poisoned").len();
            let dir = self.dir.join(format!("setup-{index}"));
            commands
                .generate(path, root, &dir)
                .map_err(|error| format!("`cigen generate` failed: {error:#}"))?;
            let text = std::fs::read_to_string(dir.join(".circleci").join("config.yml"))
                .map_err(|error| format!("reading the generated setup config: {error}"))?;
            let lines = setup::read(&text)?;
            Ok(Arc::new(Setup {
                config: config.clone(),
                lines,
                dir,
            }))
        })
        .clone()
    }
}
