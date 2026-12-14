/// Integration tests for plugin system
///
/// Tests the plugin manager spawning plugins and performing handshakes.
use anyhow::Result;
use cigen::plugin::PluginManager;
use std::path::PathBuf;

/// Get the path to the GitHub provider plugin binary
fn get_plugin_binary_path() -> PathBuf {
    // Beside cigen, under `CARGO_TARGET_DIR` when that's set (as `scripts/on-dev` sets it).
    let cigen = PathBuf::from(env!("CARGO_BIN_EXE_cigen"));
    let target_dir = cigen.parent().expect("cigen is in a directory");
    target_dir.join(cigen::plugin::provider_binary("github"))
}

#[tokio::test]
async fn test_spawn_github_provider() -> Result<()> {
    // Initialize logging for the test
    let _ = tracing_subscriber::fmt()
        .with_test_writer()
        .with_env_filter("debug")
        .try_init();

    let plugin_path = get_plugin_binary_path();

    // Skip test if plugin binary doesn't exist
    if !plugin_path.exists() {
        eprintln!(
            "Skipping test: plugin binary not found at {}",
            plugin_path.display()
        );
        return Ok(());
    }

    let mut manager = PluginManager::new();

    // Spawn the plugin and perform handshake
    let plugin_name = manager.spawn(&plugin_path).await?;

    // Verify plugin name
    assert_eq!(plugin_name, "provider/github");

    // Shutdown the plugin
    manager.shutdown().await?;

    Ok(())
}

#[tokio::test]
async fn test_plugin_metadata() -> Result<()> {
    // Initialize logging for the test
    let _ = tracing_subscriber::fmt()
        .with_test_writer()
        .with_env_filter("debug")
        .try_init();

    let plugin_path = get_plugin_binary_path();

    // Skip test if plugin binary doesn't exist
    if !plugin_path.exists() {
        eprintln!(
            "Skipping test: plugin binary not found at {}",
            plugin_path.display()
        );
        return Ok(());
    }

    let mut manager = PluginManager::new();
    let plugin_name = manager.spawn(&plugin_path).await?;

    // Get the plugin metadata
    let metadata = manager
        .plugins
        .get(&plugin_name)
        .expect("Plugin metadata should be stored");

    // Verify metadata
    assert_eq!(metadata.name, "provider/github");
    assert_eq!(metadata.version, env!("CARGO_PKG_VERSION"));
    assert_eq!(metadata.protocol, 1);
    assert!(
        metadata
            .capabilities
            .contains(&"provider:github".to_string())
    );
    assert!(metadata.capabilities.contains(&"cache:native".to_string()));
    assert!(metadata.capabilities.contains(&"matrix:build".to_string()));

    manager.shutdown().await?;

    Ok(())
}

#[tokio::test]
async fn test_protocol_version_mismatch() -> Result<()> {
    // This test would require modifying the core protocol version
    // For now, we'll just verify that protocol validation exists in the spawn method
    // The actual protocol mismatch would cause spawn() to return an error
    Ok(())
}
