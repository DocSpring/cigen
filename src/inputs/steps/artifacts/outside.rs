//! Uploads by jobs outside the needed ones (#579 review): any of them may supply a download of
//! the name, so cigen must see each one. An upload action is matched by owner and repository
//! without case, as GitHub resolves them, with its sub-actions and `upload-pages-artifact`. A
//! local action may upload anything (a composite action's steps, a JavaScript action calling
//! `@actions/artifact`): the walk that decides whether a job's steps can be placed reads the
//! config alone, with no project to read the action from. A remote action that uploads by
//! itself, or `actions/github-script` calling `@actions/artifact`, isn't seen.

/// The default artifact name of the upload action `uses` names, or `""` for an upload action
/// whose default cigen doesn't know. `None` when it isn't one.
pub(super) fn upload_action(uses: &str) -> Option<&'static str> {
    let action = (uses.trim().split('@').next().unwrap_or_default())
        .trim_end_matches('/')
        .to_ascii_lowercase();
    match action.as_str() {
        "actions/upload-artifact" => Some("artifact"),
        "actions/upload-artifact/merge" => Some("merged-artifacts"),
        "actions/upload-pages-artifact" => Some("github-pages"),
        other if other.starts_with("actions/upload-artifact/") => Some(""),
        _ => None,
    }
}
