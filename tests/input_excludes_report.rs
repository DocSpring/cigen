//! What cigen says about input excludes (#346): explain shows what each exclude removed and
//! where it was written, files a job derives stay inputs and say so, validate warns about
//! excludes that do nothing or cover a derived file, `unclaimed` reports what every job
//! excludes, and the mapping's mistakes are errors. With no exclude, matching is exactly what it
//! was: the same files, awkward names included.

mod support;

use std::path::Path;
use support::fixture_repo::FixtureRepo;

fn config(inputs: &str, run: &str) -> String {
    format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      check:\n        image: ubuntu-latest\n        inputs: {inputs}\n        steps:\n          - run: {run}\n"
    )
}

fn cigen(dir: &Path, args: &[&str]) -> (bool, String, String) {
    let output = support::cigen()
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    (
        output.status.success(),
        text(&output.stdout),
        text(&output.stderr),
    )
}

fn project(cigen_yml: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", cigen_yml)
        .write("src/main.rs", "fn main() {}\n")
        .write("plugins/chat/plugin.rb", "# chat\n")
        .write("plugins/tool.sh", "echo tool\n")
        .write("docs/guide.md", "# guide\n");
    repo.commit("tree");
    repo
}

#[test]
fn explain_shows_each_exclude_and_where_it_was_written() {
    let groups = "input_groups:\n  core: { include: ['**'], exclude: ['plugins/**'] }\n";
    let inputs = "{ include: ['@core'], exclude: ['docs/**', 'nothing/**'] }";
    let repo = project(&format!("{groups}{}", config(inputs, "sh plugins/tool.sh")));
    let (ok, out, err) = cigen(repo.path(), &["explain", "check"]);
    assert!(ok, "{err}");
    assert!(out.contains("** (2 files; 3 excluded)"), "{out}");
    assert!(
        out.contains("excluding plugins/** (@core's exclude: 2 files)"),
        "{out}"
    );
    // The job's own exclude, naming the group it took files from.
    assert!(
        out.contains("excluding docs/** (the job's exclude: 1 file)"),
        "{out}"
    );
    assert!(
        out.contains("excluding nothing/** (the job's exclude: removes nothing)"),
        "{out}"
    );
    assert!(
        out.contains("plugins/tool.sh (named in a step; inside an exclude, kept"),
        "{out}"
    );
    let (ok, json, err) = cigen(repo.path(), &["explain", "check", "--format", "json"]);
    assert!(ok, "{err}");
    let json: serde_json::Value = serde_json::from_str(&json).unwrap();
    let pattern = &json["inputs"][0]["patterns"][0];
    assert_eq!(pattern["excluded"][0]["pattern"], "plugins/**");
    assert_eq!(pattern["excluded"][0]["from"], "@core");
    assert_eq!(pattern["excluded"][1]["from"], "inputs");
    let files = pattern["files"].as_array().unwrap();
    assert!(
        !files
            .iter()
            .any(|f| f.as_str().unwrap().starts_with("plugins/")),
        "{files:?}"
    );
}

#[test]
fn validate_warns_about_excludes_that_do_nothing_or_cover_a_derived_file() {
    let inputs = "{ include: ['**'], exclude: ['plugins/**', 'gone/**'] }";
    let repo = project(&config(inputs, "sh plugins/tool.sh"));
    let (ok, _, err) = cigen(repo.path(), &["validate"]);
    assert!(ok, "{err}");
    assert!(
        err.contains("exclude `gone/**` (in inputs) removes nothing"),
        "{err}"
    );
    assert!(
        err.contains("covers `plugins/tool.sh`, which the job derives"),
        "{err}"
    );
    let inputs = "{ include: ['docs/**'], exclude: ['docs/*.md'] }";
    let (ok, _, err) = cigen(project(&config(inputs, "make")).path(), &["validate"]);
    assert!(ok, "{err}");
    assert!(
        err.contains("excludes remove every file `docs/**` matches"),
        "{err}"
    );
    // Quiet when every exclude removes something and covers nothing the job derives.
    let inputs = "{ include: ['**'], exclude: ['docs/**'] }";
    let (ok, _, err) = cigen(project(&config(inputs, "make")).path(), &["validate"]);
    assert!(ok && !err.contains("exclude"), "{err}");
}

/// A module's inputs are derived: an exclude never removes them, and explain names the module.
#[test]
fn a_modules_input_inside_an_exclude_is_kept_and_named() {
    let job = "image: ubuntu-latest\nmodules:\n  - ruby: { cache: false }\ninputs: { include: ['**'], exclude: ['Gemfile*', 'lib/**'] }\nsteps:\n  - run: bundle exec rake\n";
    let repo = support::ruby::files("github", "ubuntu-latest", "");
    repo.write(".cigen/workflows/ci/jobs/test.yml", job);
    repo.commit("excludes");
    let (ok, out, err) = cigen(repo.path(), &["explain", "test"]);
    assert!(ok, "{err}");
    assert!(
        out.contains("Gemfile.lock (inside an exclude, kept: module ruby adds it)"),
        "{out}"
    );
    let before = cigen(repo.path(), &["hash", "--job", "test"]).1;
    repo.write("Gemfile.lock", "GEM\n  specs:\n    rake (13.3.0)\n");
    repo.commit("bump rake");
    assert_ne!(before, cigen(repo.path(), &["hash", "--job", "test"]).1);
}

/// `unclaimed` reads the same resolved lists as the hash: a file every job excludes is
/// unclaimed.
#[test]
fn a_file_every_job_excludes_is_unclaimed() {
    let repo = project(&config("{ include: ['**'], exclude: ['docs/**'] }", "make"));
    let (_, out, err) = cigen(repo.path(), &["unclaimed"]);
    assert!(out.contains("docs/guide.md"), "{out}{err}");
    assert!(!out.contains("src/main.rs"), "{out}");
}

#[test]
fn the_mappings_mistakes_are_errors() {
    for (inputs, says) in [
        ("{ exclude: ['docs/**'] }", "`include` is empty"),
        (
            "{ include: [], exclude: ['docs/**'] }",
            "`include` is empty",
        ),
        ("{ include: ['**'], exclude: [] }", "`exclude` is empty"),
        (
            "{ include: ['**', 'docs/**'], exclude: ['docs/**'] }",
            "in both `include` and `exclude`",
        ),
        (
            "{ include: ['**'], exclude: ['@docs'] }",
            "takes globs, not input groups",
        ),
        (
            "{ include: ['**'], exclude: ['!docs/**'] }",
            "starts with `!`",
        ),
        (
            "{ include: ['**'], excludes: ['docs/**'] }",
            "`excludes` isn't a key here",
        ),
    ] {
        let repo = project(&config(inputs, "make"));
        let (ok, _, err) = cigen(repo.path(), &["validate"]);
        assert!(!ok, "{inputs}: {err}");
        assert!(err.contains(says), "{inputs}: {err}");
    }
}

/// With no exclude, a list selects exactly the files it did: the mapping form, and an exclude
/// that matches nothing, list the same files, awkward names and a submodule included.
#[test]
fn awkward_names_match_alike_with_or_without_the_mapping() {
    use support::submodule::with_submodule_config;
    let files = |inputs: &str| {
        let cigen_yml = format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      e2e:\n        image: ubuntu-latest\n        inputs: {inputs}\n        steps:\n          - run: make e2e\n"
        );
        let (repo, _sub) = with_submodule_config(&cigen_yml);
        for name in [
            "a b.txt",
            "[x].md",
            ".hidden/rc",
            "Mixed/Case.TXT",
            "e2e/space dir/t.ts",
        ] {
            repo.write(name, "x\n");
        }
        repo.commit("awkward");
        let (ok, json, err) = cigen(repo.path(), &["explain", "e2e", "--format", "json"]);
        assert!(ok, "{inputs}: {err}");
        let json: serde_json::Value = serde_json::from_str(&json).unwrap();
        let pattern = json["inputs"][0]["patterns"][0].clone();
        // Paths only: each repository's submodule is pinned to a commit of its own.
        let submodules: Vec<serde_json::Value> = pattern["submodules"]
            .as_array()
            .map(|all| all.iter().map(|s| s["path"].clone()).collect())
            .unwrap_or_default();
        (pattern["files"].clone(), submodules)
    };
    let list = files("['**']");
    let mapping = files("{ include: ['**'] }");
    let unmatched = files("{ include: ['**'], exclude: ['nowhere/**'] }");
    assert_eq!(list, mapping);
    assert_eq!(list, unmatched);
    assert!(list.0.as_array().unwrap().len() >= 6, "{:?}", list.0);
    assert!(!list.1.is_empty(), "{:?}", list.1);
}

/// Two excludes that both cover a file: explain counts it once, and the derived-file warning
/// names both, not whichever sorts first.
#[test]
fn overlapping_excludes_count_a_file_once_and_are_all_named() {
    let inputs = "{ include: ['**'], exclude: ['plugins/**', '*.sh'] }";
    let repo = project(&config(inputs, "sh plugins/tool.sh"));
    let (ok, out, err) = cigen(repo.path(), &["explain", "check"]);
    assert!(ok, "{err}");
    assert!(out.contains("; 2 excluded)"), "{out}");
    let (ok, _, err) = cigen(repo.path(), &["validate"]);
    assert!(ok, "{err}");
    assert!(
        err.contains(
            "excludes `*.sh` (in inputs) and `plugins/**` (in inputs) cover `plugins/tool.sh`, \
             which the job derives"
        ),
        "{err}"
    );
}

/// Derived files one exclude covers for one reason are one warning, naming the first two and
/// counting the rest, not one line each (Discourse's workspace gave 510).
#[test]
fn derived_files_an_exclude_covers_are_one_warning() {
    let inputs = "{ include: ['**'], exclude: ['tools/**'] }";
    let run = "sh tools/a.sh && sh tools/b.sh && sh tools/c.sh && sh tools/d.sh";
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &config(inputs, run))
        .write("src/main.rs", "fn main() {}\n");
    for name in ["a", "b", "c", "d"] {
        repo.write(&format!("tools/{name}.sh"), "echo\n");
    }
    repo.commit("tree");
    let (ok, _, err) = cigen(repo.path(), &["validate"]);
    assert!(ok, "{err}");
    assert_eq!(err.matches("which the job derives").count(), 1, "{err}");
    assert!(
        err.contains(
            "exclude `tools/**` (in inputs) covers `tools/a.sh`, `tools/b.sh` and 2 more, which \
             the job derives"
        ) && err.contains("so they stay inputs"),
        "{err}"
    );
}
