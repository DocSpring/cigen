use crate::actions::{ALL, Pin, with_table};
use crate::hashing::{FileHasher, PipelineValues, hash_job};
use std::path::Path;

/// A GitHub project with `ruby`, whose ruby module writes `ruby/setup-ruby`, and `docs`, whose
/// steps use no action but the checkout.
fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("integration_tests/module_ruby");
    for file in ["Gemfile", "Gemfile.lock", ".ruby-version"] {
        std::fs::copy(fixture.join(file), dir.path().join(file)).unwrap();
    }
    std::fs::write(
        dir.path().join("cigen.yml"),
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      ruby:\n        modules: [ruby]\n        \
         inputs: ['lib/**']\n        steps:\n          - run: bundle exec rspec\n      docs:\n        \
         inputs: ['docs/**']\n        steps:\n          - run: echo docs\n",
    )
    .unwrap();
    dir
}

fn hash(root: &Path, job: &str) -> String {
    let config = crate::config::load_for(&root.join("cigen.yml"), root).unwrap();
    hash_job(
        &config,
        job,
        root,
        &mut FileHasher::new(None),
        None,
        None,
        None,
        &PipelineValues::default(),
    )
    .unwrap()
    .hash
}

/// [`ALL`] with `role` moved to another commit, as a Dependabot bump leaves it.
fn bumped(role: &str) -> &'static [Pin] {
    let table: Vec<Pin> = ALL
        .iter()
        .map(|&(name, uses, tag)| {
            if name == role {
                let action = uses.split('@').next().unwrap();
                let moved: &'static str =
                    Box::leak(format!("{action}@{}", "0".repeat(40)).into_boxed_str());
                (name, moved, tag)
            } else {
                (name, uses, tag)
            }
        })
        .collect();
    Box::leak(table.into_boxed_slice())
}

#[test]
fn a_pin_bump_changes_the_hash_of_the_jobs_that_use_it_only() {
    let dir = project();
    let root = dir.path();
    let (ruby, docs) = (hash(root, "ruby"), hash(root, "docs"));

    let after = with_table(bumped("setup_ruby"), || {
        (hash(root, "ruby"), hash(root, "docs"))
    });
    assert_ne!(after.0, ruby, "the job that sets up Ruby reruns");
    assert_eq!(after.1, docs, "a job that doesn't keeps its pass");

    // Every GitHub job checks out.
    let after = with_table(bumped("checkout"), || {
        (hash(root, "ruby"), hash(root, "docs"))
    });
    assert_ne!(after.0, ruby);
    assert_ne!(after.1, docs);
}
