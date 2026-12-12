//! The JDK distributions setup-java v6.3.0 installs, and the names version files give them.

/// setup-java's distributions (its README's "Supported distributions"), but `jdkfile`, a local
/// archive cigen can't hash.
pub(super) const DISTRIBUTIONS: &[&str] = &[
    "corretto",
    "dragonwell",
    "graalvm",
    "graalvm-community",
    "jetbrains",
    "kona",
    "liberica",
    "liberica-nik",
    "microsoft",
    "oracle",
    "oracle-openjdk",
    "redhat",
    "sapmachine",
    "semeru",
    "temurin",
    "zulu",
];

/// SDKMAN's identifiers, as setup-java v6.3.0 maps them (`mapSdkmanDistribution`).
pub(super) const SDKMAN: &[(&str, &str)] = &[
    ("tem", "temurin"),
    ("sem", "semeru"),
    ("albba", "dragonwell"),
    ("zulu", "zulu"),
    ("amzn", "corretto"),
    ("graal", "graalvm"),
    ("graalce", "graalvm"),
    ("librca", "liberica"),
    ("ms", "microsoft"),
    ("oracle", "oracle"),
    ("sapmchn", "sapmachine"),
    ("jbr", "jetbrains"),
    ("dragonwell", "dragonwell"),
    ("kona", "kona"),
];

/// asdf-java's vendors, as setup-java v6.3.0 maps them (`mapAsdfDistribution`), by the vendor's
/// first word; `graalvm-community` and `oracle-graalvm` are checked first.
const ASDF: &[(&str, &str)] = &[
    ("temurin", "temurin"),
    ("adoptopenjdk", "temurin"),
    ("zulu", "zulu"),
    ("corretto", "corretto"),
    ("liberica", "liberica"),
    ("microsoft", "microsoft"),
    ("semeru", "semeru"),
    ("ibm", "semeru"),
    ("dragonwell", "dragonwell"),
    ("graalvm", "graalvm"),
    ("oracle", "oracle"),
    ("sapmachine", "sapmachine"),
    ("kona", "kona"),
    ("jetbrains", "jetbrains"),
];

/// The distribution an asdf-java vendor (`temurin`, `graalvm-community-…`) names.
pub(super) fn asdf(vendor: &str) -> Option<String> {
    let vendor = vendor.to_ascii_lowercase();
    if vendor.starts_with("graalvm-community") {
        return Some("graalvm-community".to_string());
    }
    if vendor.starts_with("oracle-graalvm") {
        return Some("graalvm".to_string());
    }
    let first = vendor.split('-').next().unwrap_or("");
    ASDF.iter()
        .find(|(name, _)| *name == first)
        .map(|(_, distribution)| distribution.to_string())
}
