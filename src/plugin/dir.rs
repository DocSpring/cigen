//! Where cigen finds the binaries it runs beside it.

use std::path::{Path, PathBuf};

/// Where the provider plugins and `cigen-starlark` are: `CIGEN_PLUGIN_DIR`, else beside the
/// running `cigen` (where install.sh and the release archives put them, and where cargo builds
/// them), else the system plugin directory. Nothing depends on where cigen was compiled.
pub fn dir() -> PathBuf {
    choose(
        std::env::var_os("CIGEN_PLUGIN_DIR"),
        std::env::current_exe().ok(),
        Path::new(SYSTEM_PLUGIN_DIR),
    )
}

const SYSTEM_PLUGIN_DIR: &str = "/usr/local/lib/cigen/plugins";

fn choose(configured: Option<std::ffi::OsString>, exe: Option<PathBuf>, system: &Path) -> PathBuf {
    if let Some(dir) = configured.filter(|dir| !dir.is_empty()) {
        return PathBuf::from(dir);
    }
    let beside_exe = exe.and_then(|exe| exe.parent().map(Path::to_path_buf));
    let has_providers = |dir: &Path| {
        ["github", "circleci"]
            .iter()
            .any(|provider| dir.join(super::provider_binary(provider)).is_file())
    };
    match beside_exe {
        Some(dir) if has_providers(&dir) => dir,
        _ if system.is_dir() => system.to_path_buf(),
        Some(dir) => dir,
        None => PathBuf::from("."),
    }
}

#[cfg(test)]
mod tests {
    use super::choose;
    use std::path::Path;

    #[test]
    fn plugins_are_found_beside_cigen_before_the_system_directory() {
        let bin = tempfile::tempdir().unwrap();
        let system = tempfile::tempdir().unwrap();
        let exe = Some(bin.path().join("cigen"));

        // No providers beside cigen: the system directory, when it exists.
        assert_eq!(choose(None, exe.clone(), system.path()), system.path());
        let missing = system.path().join("missing");
        assert_eq!(choose(None, exe.clone(), &missing), bin.path());

        std::fs::write(bin.path().join(super::super::provider_binary("github")), "").unwrap();
        assert_eq!(choose(None, exe.clone(), system.path()), bin.path());

        // CIGEN_PLUGIN_DIR wins; an empty value is ignored.
        let configured = Some("/opt/plugins".into());
        assert_eq!(
            choose(configured, exe.clone(), system.path()),
            Path::new("/opt/plugins")
        );
        assert_eq!(choose(Some("".into()), exe, system.path()), bin.path());
    }
}
