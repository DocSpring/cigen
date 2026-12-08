//! Where a module's files are: package managers and toolchains read config files in the
//! project's directory and in every directory above it, up to the project root.
use super::in_path;

/// `path` and every directory above it, ending with the root (`.`).
pub fn dirs_up(path: &str) -> Vec<String> {
    let mut dirs = vec![path.to_string()];
    let mut current = path;
    while current != "." {
        current = match current.rsplit_once('/') {
            Some((parent, _)) => parent,
            None => ".",
        };
        dirs.push(current.to_string());
    }
    dirs
}

/// The input pattern for `file` in `dir`. A pattern without a slash matches at any depth, as in
/// gitignore, so a file at the root gets a leading `/` to match only there.
pub fn anchored(dir: &str, file: &str) -> String {
    match dir {
        "." if file.contains('/') => file.to_string(),
        "." => format!("/{file}"),
        _ => in_path(dir, file),
    }
}

/// `files` in `path` and in every directory above it, as anchored patterns.
pub fn in_dirs_up(path: &str, files: &[&str]) -> Vec<String> {
    dirs_up(path)
        .iter()
        .flat_map(|dir| files.iter().map(move |file| anchored(dir, file)))
        .collect()
}

/// `remote` joined to `path`, with `.` and `..` resolved, or `None` if it leaves the root or is
/// absolute.
pub fn relative(path: &str, remote: &str) -> Option<String> {
    if remote.starts_with('/') || remote.starts_with('~') {
        return None;
    }
    let mut parts: Vec<&str> = if path == "." {
        Vec::new()
    } else {
        path.split('/').collect()
    };
    for part in remote.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            part => parts.push(part),
        }
    }
    Some(if parts.is_empty() {
        ".".to_string()
    } else {
        parts.join("/")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dirs_go_up_to_the_root() {
        assert_eq!(dirs_up("."), ["."]);
        assert_eq!(dirs_up("web"), ["web", "."]);
        assert_eq!(dirs_up("apps/web"), ["apps/web", "apps", "."]);
    }

    #[test]
    fn root_files_are_anchored() {
        assert_eq!(anchored(".", "Cargo.lock"), "/Cargo.lock");
        assert_eq!(anchored(".", ".cargo/config.toml"), ".cargo/config.toml");
        assert_eq!(anchored("crates", "Cargo.lock"), "crates/Cargo.lock");
        assert_eq!(in_dirs_up("a/b", &["x"]), ["a/b/x", "a/x", "/x"]);
    }
}
