/// Plugin system for CIGen
///
/// This module implements the plugin architecture that allows CIGen to be extended
/// with providers (CircleCI, GitHub Actions, Buildkite) and modules (language support,
/// caching, etc.) as separate processes communicating via gRPC.
pub mod config_file;
mod dir;
pub mod discovery;
pub mod framing;
pub mod install;
pub mod manager;
pub mod protocol;
pub mod stdio_transport;

/// The file name of a provider's plugin binary on this platform: `cigen-provider-github`, or
/// `cigen-provider-github.exe` on Windows.
pub fn provider_binary(provider: &str) -> String {
    format!("cigen-provider-{provider}{}", std::env::consts::EXE_SUFFIX)
}

/// The file name of the `.star` evaluator on this platform: `cigen-starlark`, or
/// `cigen-starlark.exe` on Windows.
pub fn starlark_binary() -> String {
    format!("cigen-starlark{}", std::env::consts::EXE_SUFFIX)
}

pub use dir::dir;

// Re-export commonly used types
pub use manager::PluginManager;
pub use protocol::{
    plugin_client::PluginClient,
    plugin_server::{Plugin, PluginServer},
};

#[cfg(test)]
mod tests {
    #[test]
    fn provider_binaries_carry_the_platform_suffix() {
        let expected = if cfg!(windows) {
            "cigen-provider-github.exe"
        } else {
            "cigen-provider-github"
        };
        assert_eq!(super::provider_binary("github"), expected);
    }
}
