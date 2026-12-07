fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Compile the plugin protocol. Every protobuf `map` becomes a BTreeMap, so providers that
    // iterate one emit keys in a stable order and generated output is deterministic.
    tonic_prost_build::configure()
        .btree_map(".")
        .compile_protos(&["proto/plugin.proto"], &["proto"])?;

    embed_analyze_rules()?;
    Ok(())
}

/// `analyze/rules/*.yml`, embedded as `RULE_FILES` (file name, text), sorted by name, so
/// `cigen analyze` carries its rules wherever the binary goes (`src/analyze/rule.rs`).
fn embed_analyze_rules() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR")?).join("analyze/rules");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut files = Vec::new();
    for entry in std::fs::read_dir(&dir)? {
        let path = entry?.path();
        // A `.yaml` rule would be silently left out: refuse it.
        if path
            .extension()
            .is_some_and(|extension| extension == "yaml")
        {
            return Err(format!("{}: rules are `.yml` files", path.display()).into());
        }
        if path.extension().is_some_and(|extension| extension == "yml") {
            println!("cargo:rerun-if-changed={}", path.display());
            files.push(path);
        }
    }
    files.sort();
    let mut out = String::from(
        "/// Each rule file's name and text.\npub const RULE_FILES: &[(&str, &str)] = &[\n",
    );
    for path in files {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or("a rule file name")?;
        out.push_str(&format!(
            "    ({name:?}, include_str!({:?})),\n",
            path.display().to_string()
        ));
    }
    out.push_str("];\n");
    std::fs::write(
        std::path::Path::new(&std::env::var("OUT_DIR")?).join("analyze_rules.rs"),
        out,
    )?;
    Ok(())
}
