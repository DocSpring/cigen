//! The step that puts cigen on `PATH`: the release that generated the config, checked against
//! its checksum (`cigen::plugin::install`), added to `PATH` through `$BASH_ENV`.
use crate::yaml::run_step;
use serde_yaml::Value;

pub(crate) fn install_step(version: &str) -> Value {
    let script = cigen::plugin::install::release_script(
        version,
        "${MOCKCI_TMP:-/tmp}/cigen-install",
        r#"echo "export PATH=\"$dir/bin:\$PATH\"" >> "$BASH_ENV""#,
    );
    run_step(&format!("Install cigen {version}"), &script, None)
}
