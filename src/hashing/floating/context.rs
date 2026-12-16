//! What the job being hashed on this thread fills its image references in with: its GitHub
//! matrix entry (`${{ matrix.<key> }}`, from `cigen hash --matrix`) and the CircleCI pipeline
//! values it uses (`<< pipeline.parameters.pg >>`, from `--pipeline-value`). The hasher sets it
//! for each job it hashes, so a job it needs never sees the dependent's matrix entry.

use std::cell::RefCell;
use std::collections::BTreeMap;

/// The values one job's image references are filled in with.
#[derive(Debug, Clone, Default)]
pub struct ImageContext {
    pub github_entry: Option<serde_json::Map<String, serde_json::Value>>,
    /// The pipeline values the job uses, by name (`pipeline.parameters.pg`).
    pub pipeline: BTreeMap<String, String>,
    /// The job's command inputs with `name:`, by name, each with the value its steps get (`None`
    /// for a command not run), for an image reference that names them (#806).
    pub commands: BTreeMap<String, Option<String>>,
}

thread_local! {
    static CONTEXT: RefCell<ImageContext> = RefCell::new(ImageContext::default());
}

/// Runs `f` with `context` as the image context of the job being hashed.
pub fn with_image_context<T>(context: ImageContext, f: impl FnOnce() -> T) -> T {
    let previous = CONTEXT.with(|current| current.replace(context));
    let result = f();
    CONTEXT.with(|current| current.replace(previous));
    result
}

/// The image context of the job being hashed on this thread.
pub fn image_context() -> ImageContext {
    CONTEXT.with(|current| current.borrow().clone())
}
