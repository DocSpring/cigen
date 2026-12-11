//! A script's own directory and the workspace, as the environment-file search reads them
//! (`scan.rs`): each spelling (`$(dirname "$0")`, `$GITHUB_ACTION_PATH`, `$GITHUB_WORKSPACE`)
//! is put as a path, and so is each variable set to one.

/// Spellings of a script's or an action's own directory, and of the workspace.
const OWN_DIR: &[&str] = &[
    "$(cd \"$(dirname \"$0\")\" && pwd)",
    "$(cd \"$(dirname \"${BASH_SOURCE[0]}\")\" && pwd)",
    "$(dirname \"${BASH_SOURCE[0]}\")",
    "$(dirname \"$BASH_SOURCE\")",
    "$(dirname \"$0\")",
    "$(dirname $0)",
    "${BASH_SOURCE%/*}",
    "${0%/*}",
    "${GITHUB_ACTION_PATH}",
    "$GITHUB_ACTION_PATH",
    "${{ github.action_path }}",
    "${{github.action_path}}",
];
const WORKSPACE: &[&str] = &[
    "${GITHUB_WORKSPACE}",
    "$GITHUB_WORKSPACE",
    "${{ github.workspace }}",
    "${{github.workspace}}",
];

/// `text` with each spelling of the script's own directory (`$(dirname "$0")`, an action's
/// `$GITHUB_ACTION_PATH`) and of the workspace put as a path, and each variable set to one of
/// them (`D="$(dirname "$0")"`) too.
pub(super) fn own_dirs_replaced(dir: &str, text: &str) -> String {
    let own = if dir.is_empty() { "." } else { dir };
    let mut text = text.to_string();
    for (spellings, path) in [(OWN_DIR, own), (WORKSPACE, ".")] {
        for spelling in spellings {
            if text.contains(spelling) {
                text = text.replace(spelling, path);
            }
        }
    }
    let assigned: Vec<String> = (text.lines())
        .filter_map(|line| {
            let line = line
                .trim()
                .trim_start_matches("export ")
                .trim_start_matches("local ");
            let (name, value) = line.split_once('=')?;
            let value = value.trim().trim_matches('"');
            let plain = name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
            (plain && !name.is_empty() && (value == own || value == ".")).then(|| name.to_string())
        })
        .collect();
    for name in assigned {
        let path = if text.contains(&format!("{name}={own}"))
            || text.contains(&format!("{name}=\"{own}\""))
        {
            own
        } else {
            "."
        };
        text = text
            .replace(&format!("${{{name}}}"), path)
            .replace(&format!("${name}"), path);
    }
    text
}
