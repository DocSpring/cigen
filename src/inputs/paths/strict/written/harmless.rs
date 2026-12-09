//! Writes that leave every program alone: a device, or a log or report in the project.

/// Extensions of files no program reads to decide what to run: logs, reports and data.
const DATA_EXTENSIONS: &[&str] = &[
    "log", "out", "txt", "csv", "tsv", "html", "htm", "md", "sarif", "lcov",
];

/// Files with a data extension that a program reads unnamed all the same.
const NOT_DATA: &[&str] = &["CMakeLists.txt", "requirements.txt", "constraints.txt"];

/// Directories whose files configure a program: git's (`.git/config`, `.git/hooks/*`), cargo's,
/// bundler's, and the tools that read `.config/`.
pub(in crate::inputs::paths::strict) const CONFIG_DIRECTORIES: &[&str] =
    &[".git", ".cargo", ".bundle", ".config", ".husky"];

/// Whether a write to `path` (as [`Parser::named`] gives it) leaves every program alone: a
/// device, or a log or report in the project, outside the directories that configure programs.
pub(in crate::inputs::paths::strict) fn harmless(path: &str) -> bool {
    if super::super::targets::device(path) {
        return true;
    }
    let outside = path.starts_with("~/")
        || path.starts_with('$')
        || path.starts_with('/')
        || super::super::targets::climbs(path);
    let in_config = path
        .split('/')
        .rev()
        .skip(1)
        .any(|directory| CONFIG_DIRECTORIES.contains(&directory));
    !outside && !in_config && data_file(path)
}

/// Whether `path`'s name is a log's, a report's or data's (`build.log`, `junit.xml` isn't).
pub(in crate::inputs::paths::strict) fn data_file(path: &str) -> bool {
    let name = super::file_name(path);
    let data = name.rsplit_once('.').is_some_and(|(stem, extension)| {
        !stem.is_empty() && DATA_EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str())
    });
    data && !NOT_DATA.contains(&name)
}

/// Whether `path` is, or is in, one of [`CONFIG_DIRECTORIES`].
pub(in crate::inputs::paths::strict) fn in_config_directory(path: &str) -> bool {
    path.trim_start_matches("./")
        .split('/')
        .any(|part| CONFIG_DIRECTORIES.contains(&part))
}
