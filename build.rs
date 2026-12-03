fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Compile the plugin protocol. Every protobuf `map` becomes a BTreeMap, so providers that
    // iterate one emit keys in a stable order and generated output is deterministic.
    tonic_prost_build::configure()
        .btree_map(".")
        .compile_protos(&["proto/plugin.proto"], &["proto"])?;

    Ok(())
}
