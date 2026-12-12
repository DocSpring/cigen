//! `cigen generate --output <dir>` above the project (#439): CI runs the generated steps from the
//! output directory, its checkout's root, so `cigen hash` and `cigen plan` there must hash the
//! config's own project. A monorepo package's config generated into the repository's root
//! (`--config packages/x/cigen.yml --output .`) once emitted `cigen hash --base-dir .` with no
//! `--config`, which hashed the root's config: a change to the package's inputs didn't move the
//! hash, a false skip.

mod support;

use std::path::Path;
use support::fixture_repo::FixtureRepo;

fn config(provider: &str) -> String {
    format!(
        "provider: {provider}
workflows:
  ci:
    jobs:
      build:
        image: ubuntu-latest
        inputs: ['src/**']
        steps: [{{ run: make }}]
"
    )
}

/// The `cigen hash` command the generated file runs, as arguments: `--job`, `--config` and
/// `--base-dir` with their values. A GitHub job passes them to cigen's skip-start action as its
/// `hash-args` input (#628).
fn hash_args(generated: &str) -> Vec<String> {
    let start = ["cigen hash", "hash-args:"]
        .iter()
        .find_map(|marker| generated.find(marker).map(|at| at + marker.len()))
        .unwrap_or_else(|| panic!("no hash step: {generated}"));
    let rest = generated[start..].replace("\\\n", " ");
    let line = rest.lines().next().unwrap();
    let words: Vec<&str> = line.split_whitespace().collect();
    let mut args = Vec::new();
    for pair in words.windows(2) {
        if matches!(pair[0], "--job" | "--config" | "--base-dir") {
            args.push(pair[0].to_string());
            args.push(pair[1].trim_matches(['"', ')', ';']).to_string());
        }
    }
    args
}

fn hash(repo: &Path, args: &[String]) -> String {
    let output = support::cigen()
        .current_dir(repo)
        .arg("hash")
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{args:?}: {output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    stdout.lines().last().unwrap_or_default().to_string()
}

fn generated(repo: &Path, provider: &str) -> String {
    if provider == "github" {
        return std::fs::read_to_string(repo.join(".github/workflows/ci.yml")).unwrap();
    }
    // CircleCI's setup config plans with `cigen plan`; the jobs it continues with hash.
    let setup = std::fs::read_to_string(repo.join(".circleci/config.yml")).unwrap();
    assert!(
        setup.contains("--base-dir packages/x"),
        "the setup job plans the package: {setup}"
    );
    let main = std::fs::read_to_string(repo.join(".circleci/main.yml")).unwrap();
    format!("{main}{setup}")
}

/// What CircleCI's setup job writes for the job with `cigen plan --hash-dir`, run as the
/// generated config runs it, from the output directory.
fn planned_hash(repo: &Path, setup: &str) -> String {
    let start = setup.find("cigen plan --hash-dir").expect("a plan step") + "cigen plan".len();
    let line = setup[start..].lines().next().unwrap();
    let line = line.split("||").next().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let args: Vec<String> = line
        .split_whitespace()
        .map(|word| {
            if word == "\"$dir\"" {
                dir.path().to_string_lossy().into_owned()
            } else {
                word.trim_matches('"').to_string()
            }
        })
        .collect();
    let output = support::cigen()
        .current_dir(repo)
        .arg("plan")
        .args(&args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{args:?}: {output:?}");
    let mut files: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    files.sort();
    assert_eq!(files.len(), 1, "{args:?}: {files:?}");
    std::fs::read_to_string(&files[0])
        .unwrap()
        .trim()
        .to_string()
}

/// One way to generate the package's config into the repository's root.
struct Case {
    /// Where the package's config is.
    config: &'static str,
    flags: &'static [&'static str],
    /// The `--config` the hash step gives, if any.
    hash_config: Option<&'static str>,
    /// The header's regenerate flags.
    regenerate: &'static str,
}

const CASES: &[Case] = &[
    Case {
        config: "packages/x/cigen.yml",
        flags: &["--config", "packages/x/cigen.yml", "--output", "."],
        hash_config: None,
        regenerate: " --config packages/x/cigen.yml --output .",
    },
    Case {
        config: "packages/x/cigen.yml",
        flags: &["--base-dir", "packages/x", "--output", "."],
        hash_config: None,
        regenerate: " --config packages/x/cigen.yml --output .",
    },
    // A config in a folder of the package, for the package.
    Case {
        config: "packages/x/ci/cigen.yml",
        flags: &[
            "--config",
            "ci/cigen.yml",
            "--base-dir",
            "packages/x",
            "--output",
            ".",
        ],
        hash_config: Some("ci/cigen.yml"),
        regenerate: " --config ci/cigen.yml --base-dir packages/x --output .",
    },
];

/// The package's config, generated into the repository's root, hashes the package: a change to
/// a file only it names moves the hash, and one only the root's config names doesn't. CircleCI's
/// setup job plans the same hash.
#[test]
fn a_package_config_generated_into_the_root_hashes_the_package() {
    for provider in ["github", "circleci"] {
        for case in CASES {
            let flags = case.flags;
            let repo = FixtureRepo::new();
            repo.write("cigen.yml", &config(provider))
                .write("src/a.txt", "root\n")
                .write(case.config, &config(provider))
                .write("packages/x/src/a.txt", "package\n");
            repo.commit("initial");
            let output = support::cigen()
                .current_dir(repo.path())
                .arg("generate")
                .args(flags)
                .output()
                .unwrap();
            assert!(output.status.success(), "{flags:?}: {output:?}");
            let generated = generated(repo.path(), provider);
            let args = hash_args(&generated);
            let flag = |name: &str| {
                args.windows(2)
                    .find(|pair| pair[0] == name)
                    .map(|pair| pair[1].as_str())
            };
            assert_eq!(
                flag("--base-dir"),
                Some("packages/x"),
                "{provider} {flags:?}"
            );
            assert_eq!(flag("--config"), case.hash_config, "{provider} {flags:?}");
            let before = hash(repo.path(), &args);
            if provider == "circleci" {
                assert_eq!(planned_hash(repo.path(), &generated), before, "{flags:?}");
            }
            repo.write("packages/x/src/a.txt", "package changed\n");
            repo.commit("package input");
            let after = hash(repo.path(), &args);
            assert_ne!(before, after, "{provider} {flags:?}: {args:?}");
            if provider == "circleci" {
                assert_eq!(planned_hash(repo.path(), &generated), after, "{flags:?}");
            }
            repo.write("src/a.txt", "root changed\n");
            repo.commit("root input");
            assert_eq!(hash(repo.path(), &args), after, "{provider} {flags:?}");
            // The header regenerates the same files from the output directory.
            let header = format!("# Regenerate with: cigen generate{}\n", case.regenerate);
            assert!(
                generated.contains(&header),
                "{provider} {flags:?}: {generated}"
            );
        }
    }
}
