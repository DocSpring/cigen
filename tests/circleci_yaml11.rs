//! CircleCI reads YAML 1.1, where unquoted `yes`, `1_000` or `1:20` aren't strings. cigen writes
//! YAML 1.2, so the CircleCI provider quotes every string YAML 1.1 would read as something else:
//! no generated CircleCI config has a plain scalar the two versions read differently.

use cigen::yaml11::plain_scalars_read_differently;
use std::path::Path;

#[test]
fn generated_circleci_configs_read_the_same_in_yaml_1_1() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("integration_tests");
    let mut checked = 0;
    for fixture in std::fs::read_dir(&root).unwrap().flatten() {
        let dir = fixture.path().join(".circleci");
        for file in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let text = std::fs::read_to_string(file.path()).unwrap();
            let found = plain_scalars_read_differently(&text).unwrap();
            assert!(found.is_empty(), "{}: {found:?}", file.path().display());
            checked += 1;
        }
    }
    assert!(checked >= 4, "found only {checked} CircleCI configs");

    let main = std::fs::read_to_string(root.join("circleci_rails/.circleci/main.yml")).unwrap();
    for quoted in [
        "RUN_SLOW: 'yes'",
        "RETRIES: '1_000'",
        "TIMEOUT: '1:20'",
        "RELEASED: '2026-12-04'",
        "MODE: '007'",
    ] {
        assert!(main.contains(quoted), "{quoted} in\n{main}");
    }
}
