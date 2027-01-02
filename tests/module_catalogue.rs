//! The module catalogue: every module in the registry has its docs, its skill, documented
//! parameters, a golden fixture for each provider it supports, actions pinned to commits, and
//! output mockci accepts. The index, `src/modules/README.md`, is generated from the registry.
//!
//! After adding or changing a module, refresh the index with
//! `CIGEN_UPDATE_GOLDEN=1 cargo test --test module_catalogue`.

mod support;

use cigen::modules::{Context, ModuleSpec, REGISTRY, catalogue, load};
use cigen::schema::{ModuleUse, Step};
use serde_yaml::Value;
use std::path::PathBuf;

fn fixture(spec: &ModuleSpec) -> PathBuf {
    support::repo_root()
        .join("integration_tests")
        .join(format!("module_{}", spec.name))
}

/// The first job in the module's fixture that uses it: the module as it lists it, and its image.
fn first_use(spec: &ModuleSpec) -> (ModuleUse, String) {
    let text = std::fs::read_to_string(fixture(spec).join("cigen.yml")).unwrap();
    let config: Value = serde_yaml::from_str(&text).unwrap();
    let jobs = config["workflows"]
        .as_mapping()
        .into_iter()
        .flat_map(|workflows| workflows.values())
        .flat_map(|workflow| {
            workflow["jobs"]
                .as_mapping()
                .into_iter()
                .flat_map(|jobs| jobs.values())
        });
    for job in jobs {
        for module in job["modules"].as_sequence().into_iter().flatten() {
            let module: ModuleUse = serde_yaml::from_value(module.clone()).unwrap();
            if module.name == spec.name {
                let image = job["image"].as_str().unwrap_or_default().to_string();
                return (module, image);
            }
        }
    }
    panic!("no job in {}'s fixture uses it", spec.name);
}

#[test]
fn the_index_is_generated_from_the_registry() {
    let path = support::repo_root().join("src/modules/README.md");
    let generated = catalogue::index_markdown();
    if std::env::var("CIGEN_UPDATE_GOLDEN").is_ok_and(|value| value == "1") {
        std::fs::write(&path, &generated).unwrap();
    }
    let committed = std::fs::read_to_string(&path).unwrap_or_default();
    assert_eq!(
        committed, generated,
        "src/modules/README.md is out of date: run \
         `CIGEN_UPDATE_GOLDEN=1 cargo test --test module_catalogue`"
    );
}

#[test]
fn every_module_has_a_skill() {
    for spec in REGISTRY {
        let frontmatter = spec
            .skill
            .strip_prefix("---\n")
            .and_then(|rest| rest.split_once("\n---\n"))
            .map(|(frontmatter, _)| frontmatter)
            .unwrap_or_else(|| panic!("{}: SKILL.md has no frontmatter", spec.name));
        assert!(
            frontmatter
                .lines()
                .any(|line| line == format!("name: {}", spec.name)),
            "{}: SKILL.md's frontmatter `name` must be the module's name",
            spec.name
        );
        assert!(
            frontmatter
                .lines()
                .any(|line| line.starts_with("description: ") && line.len() > 40),
            "{}: SKILL.md needs a `description` saying when to use it",
            spec.name
        );
    }
}

#[test]
fn every_readme_documents_exactly_its_parameters() {
    for spec in REGISTRY {
        assert!(
            spec.readme
                .starts_with(&format!("# `{}` module\n", spec.name)),
            "{}: README.md must start with its title",
            spec.name
        );
        let section = spec
            .readme
            .split("\n## Parameters\n")
            .nth(1)
            .and_then(|rest| rest.split("\n## ").next())
            .unwrap_or_else(|| panic!("{}: README.md has no `## Parameters`", spec.name));
        let documented: Vec<&str> = section
            .lines()
            .filter_map(|line| line.strip_prefix("| `"))
            .filter_map(|rest| rest.split('`').next())
            .collect();
        let declared: Vec<&str> = spec.parameters.iter().map(|p| p.name).collect();
        assert_eq!(
            documented, declared,
            "{}: the README's parameter table must list exactly the module's parameters, in order",
            spec.name
        );
    }
}

#[test]
fn every_module_has_a_golden_fixture_per_provider() {
    for spec in REGISTRY {
        let dir = fixture(spec);
        for provider in spec.providers {
            let output = match *provider {
                "github" => ".github/workflows",
                "circleci" => ".circleci",
                other => panic!("{}: no fixture layout for provider `{other}`", spec.name),
            };
            assert!(
                dir.join(output).is_dir(),
                "{}: {} needs {output}/ (add the fixture to tests/golden_fixtures.rs)",
                spec.name,
                dir.display()
            );
        }
        let workflows = dir.join(".github/workflows");
        if workflows.is_dir() {
            for entry in std::fs::read_dir(&workflows).unwrap() {
                let path = entry.unwrap().path();
                cigen_mockci::workflow::load(&path)
                    .unwrap_or_else(|error| panic!("{}: {error:#}", path.display()));
            }
        }
    }
}

#[test]
fn modules_pin_actions_to_commits() {
    for spec in REGISTRY {
        let (module, image) = first_use(spec);
        let root = fixture(spec);
        let module = load(
            &module,
            &Context {
                root: &root,
                image: &image,
                job: "test",
                hashed: false,
                env: Vec::new(),
                default_branch: "main",
            },
        )
        .unwrap_or_else(|error| panic!("{}: {error:#}", spec.name));
        for provider in spec.providers {
            let expansion = module.expand(provider).unwrap();
            for step in expansion.before.iter().chain(&expansion.after) {
                // A local action is cigen's own file, written beside the workflow.
                if let Step::Uses(uses) = step
                    && !uses.uses.starts_with("./.github/cigen/")
                {
                    let sha = uses.uses.rsplit_once('@').map(|(_, sha)| sha).unwrap_or("");
                    assert!(
                        sha.len() == 40 && sha.chars().all(|c| c.is_ascii_hexdigit()),
                        "{}: `{}` must be pinned to a full commit SHA",
                        spec.name,
                        uses.uses
                    );
                }
            }
        }
    }
}
