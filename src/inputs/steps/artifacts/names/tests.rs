use super::{Combination, expand, expanded};

/// The names `name` takes with the matrix written in `yaml`.
fn names(yaml: &str, name: &str) -> Option<Vec<String>> {
    let matrix: serde_yaml::Mapping = serde_yaml::from_str(yaml).unwrap();
    let combinations = expand(&matrix)?;
    expanded(name, Some(&combinations))
}

const BY_OS_ARCH: &str = "build-${{ matrix.os }}-${{ matrix.arch }}";

#[test]
fn an_include_that_fits_no_combination_runs_with_only_its_own_keys() {
    let both = "os: [linux]\narch: [x64]\ninclude:\n  - os: mac\n    arch: arm\n";
    assert_eq!(
        names(both, BY_OS_ARCH).unwrap(),
        ["build-linux-x64", "build-mac-arm"]
    );
    // GitHub reads a key the combination doesn't set as empty.
    let partial = "os: [linux]\narch: [x64]\ninclude:\n  - os: win\n";
    assert_eq!(
        names(partial, BY_OS_ARCH).unwrap(),
        ["build-linux-x64", "build-win-"]
    );
}

#[test]
fn an_include_that_fits_extends_the_combinations_it_fits() {
    let extra = "os: [linux, mac]\ninclude:\n  - os: mac\n    arch: arm\n  - kind: full\n";
    assert_eq!(
        names(extra, BY_OS_ARCH).unwrap(),
        ["build-linux-", "build-mac-arm"]
    );
    // Only an include list: each entry is a combination.
    let only = "include:\n  - os: linux\n  - os: mac\n";
    assert_eq!(
        names(only, "b-${{ matrix.os }}").unwrap(),
        ["b-linux", "b-mac"]
    );
}

#[test]
fn exclude_drops_the_combinations_it_matches() {
    let yaml = "os: [linux, mac]\narch: [x64, arm]\nexclude:\n  - os: mac\n    arch: x64\n";
    assert_eq!(
        names(yaml, BY_OS_ARCH).unwrap(),
        ["build-linux-arm", "build-linux-x64", "build-mac-arm"]
    );
}

#[test]
fn a_matrix_cigen_cant_read_is_unknown() {
    assert!(names("os: ${{ fromJSON(x) }}\n", "b").is_none());
    assert!(names("os: [\"a b\"]\n", "b").is_none());
    assert!(names("os: [linux]\ninclude: ${{ x }}\n", "b").is_none());
}

#[test]
fn a_name_expands_only_from_known_combinations() {
    let combination: Combination = [("os".to_string(), "linux".to_string())].into();
    let combinations = [combination];
    let known = |name: &str| expanded(name, Some(&combinations));
    assert_eq!(known("dist"), Some(vec!["dist".into()]));
    assert_eq!(
        known("app-${{github.sha}}"),
        Some(vec!["app-${{ github.sha }}".into()])
    );
    assert_eq!(known("build-${{ env.OS }}"), None);
    assert_eq!(known("build-${{ inputs.os }}"), None);
    assert_eq!(expanded("build-${{ matrix.os }}", None), None);
}

/// GitHub's `==`: strings without case, a string and a number or boolean as numbers.
#[test]
fn matrix_values_compare_as_github_compares_them() {
    let matrix = "os: [linux, Mac]\nexclude:\n  - os: mac\n";
    assert_eq!(
        names(matrix, "b-${{ matrix.os }}"),
        Some(vec!["b-linux".to_string()])
    );
    let matrix = "v: [1, 2]\nexclude:\n  - v: '1.0'\n";
    assert_eq!(
        names(matrix, "b-${{ matrix.v }}"),
        Some(vec!["b-2".to_string()])
    );
    let matrix = "on: [true, false]\nexclude:\n  - on: 1\n";
    assert_eq!(
        names(matrix, "b-${{ matrix.on }}"),
        Some(vec!["b-false".to_string()])
    );
}

/// #579 round 6: GitHub matches matrix keys without case, in a name and in `include`.
#[test]
fn matrix_keys_match_without_case() {
    assert_eq!(
        names("os: [linux]\n", "o-${{ matrix.OS }}"),
        Some(vec!["o-linux".into()])
    );
    let include = "os: [linux]\ninclude:\n  - OS: linux\n    arch: arm\n";
    assert_eq!(
        names(include, "${{ matrix.os }}-${{ matrix.arch }}"),
        Some(vec!["linux-arm".into()])
    );
    assert!(names("os: [linux]\nOS: [mac]\n", "a").is_none());
    // An entry holding two spellings of one key: GitHub checks each, so it matches nothing.
    let excl = "os: [linux, mac]\nexclude:\n  - os: linux\n    OS: mac\n";
    assert!(names(excl, "b-${{ matrix.os }}").is_none());
    let inc = "os: [linux]\ninclude:\n  - os: linux\n    OS: mac\n    arch: arm\n";
    assert!(names(inc, "b-${{ matrix.os }}").is_none());
    let exclude = "os: [linux, mac]\nexclude:\n  - OS: mac\n";
    assert_eq!(
        names(exclude, "${{ matrix.os }}"),
        Some(vec!["linux".into()])
    );
}
