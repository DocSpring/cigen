//! #554: a Rust source compiles in files with `include_str!`, `include_bytes!` and `include!`,
//! often from outside its crate (`include_str!("../../docs/schema.md")`). cigen derives them, so
//! a job whose inputs are the crate's folder reruns when such a file changes. Before, it skipped,
//! and the build it skipped would have changed.

mod support;

use serde_json::Value;
use std::path::Path;
use support::fixture_repo::FixtureRepo;
use support::partial_clone::{PartialClone, git, serve};

const CONFIG: &str = "provider: github\nworkflows:\n  ci:\n    jobs:\n      build:\n        \
    image: rust:latest\n        inputs: ['app/**']\n        steps:\n          - run: cargo build\n";

/// A project whose crate in `app/` compiles in `source`'s includes, beside `docs/` and `data/`.
fn origin(source: &str) -> FixtureRepo {
    let origin = FixtureRepo::new();
    origin
        .write("cigen.yml", CONFIG)
        .write("app/Cargo.toml", "[package]\nname = \"app\"\n")
        .write("app/src/lib.rs", source)
        .write("app/src/table.txt", "in the crate\n")
        .write("docs/schema.md", "schema 1\n")
        .write("docs/other.md", "other 1\n")
        .write("data/x.json", "{}\n");
    serve(&origin);
    origin.commit("initial");
    origin
}

fn cigen(dir: &Path, args: &[&str]) -> String {
    let output = support::cigen()
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// The job's hash in a full and in a sparse checkout (only `app/` and the config), which agree.
fn both(origin: &FixtureRepo) -> String {
    let full = PartialClone::new(origin, &["/*"], false);
    let sparse = PartialClone::new(origin, &["/app/", "/cigen.yml"], true);
    let hash = cigen(&full.path(), &["hash", "--job", "build"]);
    assert_eq!(
        hash,
        cigen(&sparse.path(), &["hash", "--job", "build"]),
        "full and sparse"
    );
    hash
}

fn edit(origin: &FixtureRepo, path: &str, contents: &str) {
    origin.write(path, contents);
    git(origin.path(), &["add", "--all"]);
    origin.commit("edit");
}

fn explain(origin: &FixtureRepo) -> Value {
    let full = PartialClone::new(origin, &["/*"], false);
    serde_json::from_str(&cigen(
        &full.path(),
        &["explain", "build", "--format", "json"],
    ))
    .unwrap()
}

#[test]
fn an_edit_to_a_file_compiled_in_from_outside_the_inputs_moves_the_hash() {
    let origin = origin("pub const S: &str = include_str!(\"../../docs/schema.md\");\n");
    let before = both(&origin);
    edit(&origin, "docs/other.md", "other 2\n");
    assert_eq!(before, both(&origin), "a file nothing includes");
    edit(&origin, "docs/schema.md", "schema 2\n");
    assert_ne!(before, both(&origin), "the compiled-in file");
}

#[test]
fn a_path_from_cargo_manifest_dir_is_read() {
    let origin = origin(
        "pub const X: &[u8] = include_bytes!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/../data/x.json\"));\n",
    );
    let before = both(&origin);
    edit(&origin, "data/x.json", "{\"a\": 1}\n");
    assert_ne!(before, both(&origin));
}

/// Starting to include a file reruns the job (the source changed), and from then on an edit to
/// that file does: no `inputs` list to keep up to date.
#[test]
fn a_file_included_later_counts_from_then_on() {
    let origin = origin("pub fn f() {}\n");
    edit(
        &origin,
        "app/src/lib.rs",
        "pub const S: &str = include_str!(\"../../docs/other.md\");\n",
    );
    let before = both(&origin);
    edit(&origin, "docs/other.md", "other 2\n");
    assert_ne!(before, both(&origin));
}

#[test]
fn explain_names_the_source_that_compiles_a_file_in() {
    let origin = origin(
        "pub const S: &str = include_str!(\"../../docs/schema.md\");\n\
         pub const T: &str = include_str!(\"table.txt\");\n",
    );
    let explained = explain(&origin);
    let files = explained["derived"]["files"].as_array().unwrap();
    let compiled: Vec<&Value> = files
        .iter()
        .filter(|file| file["reason"] == "compiled in")
        .collect();
    // `table.txt` is in `app/**` already: hashed once, as a declared input.
    assert_eq!(compiled.len(), 1, "{files:?}");
    assert_eq!(compiled[0]["path"], "docs/schema.md");
    assert_eq!(compiled[0]["by"], "app/src/lib.rs");
    let full = PartialClone::new(&origin, &["/*"], false);
    let text = cigen(&full.path(), &["explain", "build"]);
    assert!(
        text.contains("docs/schema.md (compiled in by app/src/lib.rs)"),
        "{text}"
    );
}

/// A `.rs` file compiled in with `include!` compiles in files of its own, from its own directory
/// (rustc reads `include_str!("data.md")` in `shared/common.rs` as `shared/data.md`): an edit to
/// one reruns the job, however deep (#562 review).
#[test]
fn an_included_source_compiles_in_files_of_its_own() {
    let origin = origin("include!(\"../../shared/common.rs\");\n");
    edit(
        &origin,
        "shared/common.rs",
        "pub const D: &str = include_str!(\"data.md\");\ninclude!(\"deeper/more.rs\");\n",
    );
    edit(&origin, "shared/data.md", "data 1\n");
    edit(
        &origin,
        "shared/deeper/more.rs",
        "pub const M: &[u8] = include_bytes!(\"../../data/x.json\");\n",
    );
    let before = both(&origin);
    edit(&origin, "shared/data.md", "data 2\n");
    let after_data = both(&origin);
    assert_ne!(before, after_data, "shared/data.md");
    edit(&origin, "data/x.json", "{\"b\": 2}\n");
    assert_ne!(after_data, both(&origin), "data/x.json, two includes deep");
    let files = &explain(&origin)["derived"]["files"];
    let by = |path: &str| {
        files
            .as_array()
            .unwrap()
            .iter()
            .find(|file| file["path"] == path)
            .map(|file| file["by"].clone())
    };
    assert_eq!(
        by("shared/data.md"),
        Some("shared/common.rs".into()),
        "{files}"
    );
    assert_eq!(
        by("data/x.json"),
        Some("shared/deeper/more.rs".into()),
        "{files}"
    );
}

/// rustc parses an `include!` target as Rust whatever its name, so what it includes counts; an
/// `include_bytes!` or `include_str!` target is data, even a `.rs` file (#562 review, round 2).
#[test]
fn what_an_include_target_compiles_in_depends_on_the_macro() {
    let origin = origin(
        "include!(\"../../shared/gen.in\");\ninclude!(\"../../shared/table\");\n\
         pub const T: &[u8] = include_bytes!(\"../../shared/tmpl.rs\");\n",
    );
    edit(
        &origin,
        "shared/gen.in",
        "pub const D: &str = include_str!(\"data.md\");\n",
    );
    edit(
        &origin,
        "shared/table",
        "pub const E: &str = include_str!(\"t.md\");\n",
    );
    edit(
        &origin,
        "shared/tmpl.rs",
        "const H: &str = include_str!(\"/etc/hostname\");\n",
    );
    edit(&origin, "shared/data.md", "data 1\n");
    edit(&origin, "shared/t.md", "t 1\n");
    // tmpl.rs is data: its include of a file outside the project doesn't make the job run.
    let before = both(&origin);
    assert_eq!(before, both(&origin), "a stable hash");
    edit(&origin, "shared/data.md", "data 2\n");
    let after_data = both(&origin);
    assert_ne!(before, after_data, "include! of gen.in");
    edit(&origin, "shared/t.md", "t 2\n");
    assert_ne!(
        after_data,
        both(&origin),
        "include! of an extensionless file"
    );
}

/// A file two crates include is read in each: `CARGO_MANIFEST_DIR` in it names each crate's
/// directory in turn, so each crate's file counts (#562 review, round 2).
#[test]
fn a_file_two_crates_include_is_read_in_each() {
    let origin = origin("include!(\"../../shared/common.rs\");\n");
    edit(
        &origin,
        "cigen.yml",
        &CONFIG.replace(
            "['app/**']",
            "['app/src/**', 'app/Cargo.toml', 'other/src/**', 'other/Cargo.toml']",
        ),
    );
    edit(&origin, "other/Cargo.toml", "[package]\nname = \"other\"\n");
    edit(
        &origin,
        "other/src/lib.rs",
        "include!(\"../../shared/common.rs\");\n",
    );
    edit(
        &origin,
        "shared/common.rs",
        "pub const X: &str = include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/assets/x.md\"));\n",
    );
    edit(&origin, "app/assets/x.md", "app 1\n");
    edit(&origin, "other/assets/x.md", "other 1\n");
    let full = PartialClone::new(&origin, &["/*"], false);
    let mut before = cigen(&full.path(), &["hash", "--job", "build"]);
    for (path, text) in [
        ("app/assets/x.md", "app 2\n"),
        ("other/assets/x.md", "other 2\n"),
    ] {
        edit(&origin, path, text);
        let full = PartialClone::new(&origin, &["/*"], false);
        let after = cigen(&full.path(), &["hash", "--job", "build"]);
        assert_ne!(before, after, "{path}");
        before = after;
    }
}

/// A file outside the project can't be hashed: the hash is a value used once, so the job runs.
#[test]
fn a_file_compiled_in_from_outside_the_project_makes_the_job_run() {
    let origin = origin("pub const S: &str = include_str!(\"/etc/hostname\");\n");
    let full = PartialClone::new(&origin, &["/*"], false);
    let text = cigen(&full.path(), &["explain", "build"]);
    assert!(text.contains("compiles in `/etc/hostname`"), "{text}");
    assert_ne!(
        cigen(&full.path(), &["hash", "--job", "build"]),
        cigen(&full.path(), &["hash", "--job", "build"]),
        "a value used once"
    );
}
