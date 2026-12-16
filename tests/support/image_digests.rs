//! The job's hash as an image's digest moves (#807): a `CIGEN_IMAGE_DIGESTS` file stands in for
//! the registry.

use std::path::Path;

/// `cigen hash --job test` with `tag`'s digest set to `digest`; every other reference resolves
/// to one fixed digest. A `.git/command-outputs.json` stands in for the job's command inputs'
/// outputs when there is one.
pub fn hash_with(root: &Path, tag: &str, digest: char) -> String {
    let file = root.join(".git/digests.json");
    let digests = serde_json::json!({
        tag: format!("sha256:{}", digest.to_string().repeat(64)),
        "*": format!("sha256:{}", "f".repeat(64)),
    });
    std::fs::write(&file, digests.to_string()).unwrap();
    let mut cigen = super::cigen();
    let outputs = root.join(".git/command-outputs.json");
    if outputs.exists() {
        cigen.env(
            "CIGEN_COMMAND_OUTPUTS_FILE",
            format!("file://{}", outputs.display()),
        );
    }
    let output = cigen
        .current_dir(root)
        .env("CIGEN_IMAGE_DIGESTS", format!("file://{}", file.display()))
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[derive(Debug, PartialEq, Eq)]
pub enum Moved {
    /// The hash changes when the tag moves: the job reruns.
    Reruns,
    /// The hash stays: the tag isn't something the job depends on.
    Same,
    /// The hash differs every time: the job always runs.
    Unhashable,
}

/// What the job's hash does when `tag` moves to a new image.
pub fn when_moves(dir: &tempfile::TempDir, tag: &str) -> Moved {
    let before = hash_with(dir.path(), tag, 'a');
    if before != hash_with(dir.path(), tag, 'a') {
        return Moved::Unhashable;
    }
    if before == hash_with(dir.path(), tag, 'b') {
        Moved::Same
    } else {
        Moved::Reruns
    }
}
