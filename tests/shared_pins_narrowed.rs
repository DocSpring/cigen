//! #555: a job that lists `toolchains` drops from `mise.toml`, `.mise.toml` and
//! `.tool-versions` only the pins of other families' core toolchains. A Rust job reran when
//! `mise.toml` pinned a newer Node; now it reruns on any other pin (a package, a tool it may run
//! under another name) and on anything but `[tools]`, and a job that runs mise keeps them all.

mod support;

use support::fixture_repo::FixtureRepo;

const MISE: &str = "[tools]\nrust = \"1.80\"\nnode = \"22.11\"\n\"asdf:asdf-community/asdf-python\" = \"3.12\"\nshellcheck = \"0.10\"\nripgrep = \"14.1\"\n\"cargo:cargo-deny\" = \"3.3\"\n\n[env]\nRUSTFLAGS = \"-D warnings\"\n";
const TOOL_VERSIONS: &str = "rust 1.80.0\nnodejs 22.11.0\nshellcheck 0.10.0\n";

fn project(toolchains: &str, run: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      build:\n        image: rust:latest\n\
             {toolchains}        inputs: ['src/**']\n        steps:\n          - run: {run}\n"
        ),
    )
    .write("src/lib.rs", "pub fn f() {}\n")
    .write("tools/check.sh", "echo checking\n")
    .write("mise.toml", MISE)
    .write(".tool-versions", TOOL_VERSIONS);
    repo.commit("initial");
    repo
}

fn hash(repo: &FixtureRepo) -> String {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "build"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// Whether editing `path` from `from` to `to` moves the job's hash.
fn moves(repo: &FixtureRepo, path: &str, from: &str, to: &str) -> bool {
    let before = hash(repo);
    let original = std::fs::read_to_string(repo.path().join(path)).unwrap();
    repo.write(path, &original.replace(from, to));
    repo.commit("edit");
    let after = hash(repo);
    repo.write(path, &original);
    repo.commit("back");
    assert_eq!(hash(repo), before, "the hash is stable");
    before != after
}

const RUST: &str = "        toolchains: [rust]\n";

#[test]
fn a_narrowed_job_ignores_other_families_toolchains() {
    let repo = project(RUST, "cargo test");
    assert!(!moves(&repo, "mise.toml", "22.11", "24.0"));
    assert!(!moves(&repo, "mise.toml", "3.12", "3.13"), "asdf's python");
    assert!(!moves(
        &repo,
        ".tool-versions",
        "nodejs 22.11.0",
        "nodejs 24.0.0"
    ));
}

#[test]
fn a_narrowed_job_reruns_on_its_own_pins_and_the_rest_of_the_file() {
    let repo = project(RUST, "cargo test");
    assert!(moves(&repo, "mise.toml", "1.80", "1.81"));
    assert!(moves(&repo, "mise.toml", "-D warnings", "-D clippy::all"));
    assert!(moves(&repo, ".tool-versions", "rust 1.80.0", "rust 1.81.0"));
    // Not TOML any more: the whole file counts.
    assert!(moves(&repo, "mise.toml", "[tools]", "[tools"));
    // Its own toolchain through asdf or vfox (#568 review).
    for spelling in [
        "asdf:asdf-community/asdf-rust",
        "vfox:version-fox/vfox-rust",
    ] {
        repo.write(
            "mise.toml",
            &MISE.replace("rust = ", &format!("\"{spelling}\" = ")),
        );
        repo.commit(spelling);
        assert!(moves(&repo, "mise.toml", "1.80", "1.81"), "{spelling}");
    }
}

/// No list says what a job runs: a package, or a tool run under another name (`ripgrep` as
/// `rg`, through a Makefile), keeps its pin (#568 review).
#[test]
fn every_pin_but_another_families_toolchain_counts() {
    let repo = project(RUST, "cargo test");
    assert!(moves(&repo, "mise.toml", "0.10", "0.11"));
    assert!(moves(&repo, "mise.toml", "14.1", "14.2"));
    assert!(moves(&repo, "mise.toml", "3.3", "2.8"));
    assert!(moves(
        &repo,
        ".tool-versions",
        "shellcheck 0.10.0",
        "shellcheck 0.11.0"
    ));
}

#[test]
fn a_family_the_steps_run_counts() {
    let repo = project(RUST, "cargo test && node tools/check.js");
    assert!(moves(&repo, "mise.toml", "22.11", "24.0"));
    assert!(moves(
        &repo,
        ".tool-versions",
        "nodejs 22.11.0",
        "nodejs 24.0.0"
    ));
}

/// A package runs on its family's runtime: a Python job that runs `prettier` from `npm:prettier`
/// keeps Node's pin, and a Node job running `pre-commit` from `pipx:pre-commit` keeps Python's
/// (#568 review).
#[test]
fn a_package_keeps_its_runtimes_pin() {
    let cases = [
        (
            "        toolchains: [python]\n",
            "prettier --check docs",
            "\"npm:prettier\" = \"3.3\"",
            "node",
            "22.11",
            "24.0",
        ),
        (
            "        toolchains: [node]\n",
            "pre-commit run --all-files",
            "\"pipx:pre-commit\" = \"4.0\"",
            "python",
            "3.12",
            "3.13",
        ),
    ];
    for (toolchains, run, package, family, from, to) in cases {
        let repo = project(toolchains, run);
        let mise = format!("[tools]\nnode = \"22.11\"\npython = \"3.12\"\n{package}\n");
        repo.write("mise.toml", &mise).write(".tool-versions", "");
        repo.commit("a package");
        assert!(moves(&repo, "mise.toml", from, to), "{family} for {run}");
        // Without the package, the other family's pin is dropped.
        repo.write("mise.toml", &mise.replace(package, ""));
        repo.commit("no package");
        assert!(
            !moves(&repo, "mise.toml", from, to),
            "{family} without {package}"
        );
    }
}

/// `terragrunt` runs Terraform or OpenTofu (#568 review).
#[test]
fn terragrunt_keeps_the_terraform_pins() {
    let repo = project("        toolchains: [node]\n", "terragrunt plan");
    repo.write("mise.toml", "[tools]\nopentofu = \"1.8\"\n")
        .write(".terraform-version", "1.9.0\n");
    repo.commit("tofu");
    assert!(moves(&repo, "mise.toml", "1.8", "1.9"));
    assert!(moves(&repo, ".terraform-version", "1.9.0", "1.10.0"));
}

/// mise installs every pin and runs tasks cigen doesn't read (`mise run lint`, a task file).
#[test]
fn a_job_that_runs_mise_keeps_every_pin() {
    for run in ["mise run lint", "mise install && cargo test"] {
        let repo = project(RUST, run);
        assert!(moves(&repo, "mise.toml", "22.11", "24.0"), "{run}");
        assert!(
            moves(&repo, ".tool-versions", "nodejs 22.11.0", "nodejs 24.0.0"),
            "{run}"
        );
    }
}

#[test]
fn a_job_without_toolchains_hashes_the_whole_file() {
    let repo = project("", "cargo test");
    assert!(moves(&repo, "mise.toml", "22.11", "24.0"));
    assert!(moves(
        &repo,
        ".tool-versions",
        "nodejs 22.11.0",
        "nodejs 24.0.0"
    ));
}
