//! #445: a pnpm project that depends on a package through a symbolic link git tracks
//! (`"@scope/api": "link:packages/client-ts"`, with `web/packages/client-ts` a link to
//! `../../packages/client-ts`) can skip, and changing the linked package, or where the link
//! points, reruns it.
#![cfg(unix)]

mod support;

use cigen_mockci::Simulator;
use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

fn fixture(link: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "modules:\n  - node: { path: web }\ninputs: \"web/src/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: cd web && pnpm test\n",
        )
        .write(".nvmrc", "22\n")
        .write(
            "web/package.json",
            &format!(
                "{{\"packageManager\": \"pnpm@9.15.0\", \"dependencies\": {{\"@scope/api\": \"{link}\"}}}}\n"
            ),
        )
        .write("web/pnpm-lock.yaml", "lockfileVersion: '9.0'\n")
        .write("web/src/index.js", "export const one = 1;\n")
        .write("packages/client-ts/package.json", "{\"name\": \"@scope/api\"}\n")
        .write("packages/client-ts/src/index.ts", "export const a = 1;\n")
        .write("packages/other/package.json", "{\"name\": \"@scope/other\"}\n");
    std::fs::create_dir_all(repo.path().join("web/packages")).unwrap();
    std::os::unix::fs::symlink(
        "../../packages/client-ts",
        repo.path().join("web/packages/client-ts"),
    )
    .unwrap();
    // A link to a folder that holds the package, as a whole `vendor` folder may be.
    std::os::unix::fs::symlink("../packages", repo.path().join("web/vendor")).unwrap();
    repo
}

fn node_simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = simulator(repo);
    sim.stub_action("pnpm/action-setup", [])
        .stub_action("actions/setup-node", [])
        .provide_command("pnpm", "echo \"pnpm $*\"\n")
        .unwrap();
    sim
}

/// The job runs, then skips; after `change` it runs again.
fn skips_then_reruns(link: &str, change: &dyn Fn(&FixtureRepo), what: &str) {
    let repo = fixture(link);
    repo.generate();
    let mut sim = node_simulator(&repo);
    let first = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    let again = sim.run(WORKFLOW, &push(&first)).unwrap();
    assert!(!tests_ran(&again), "{link}: the job must skip\n{again}");
    change(&repo);
    let changed = repo.commit(what);
    let run = sim.run(WORKFLOW, &push(&changed)).unwrap();
    assert!(tests_ran(&run), "{link}: {what} must rerun the job\n{run}");
}

#[test]
fn a_package_through_a_tracked_link_skips_and_reruns_when_it_changes() {
    for link in [
        "link:packages/client-ts",
        "link:vendor/client-ts",
        "file:packages/client-ts",
    ] {
        skips_then_reruns(
            link,
            &|repo| {
                repo.write(
                    "packages/client-ts/package.json",
                    "{\"name\": \"changed\"}\n",
                );
            },
            "change the linked package's manifest",
        );
    }
}

#[test]
fn pointing_the_link_elsewhere_reruns_the_job() {
    skips_then_reruns(
        "link:packages/client-ts",
        &|repo| {
            let link = repo.path().join("web/packages/client-ts");
            std::fs::remove_file(&link).unwrap();
            std::os::unix::fs::symlink("../../packages/other", &link).unwrap();
        },
        "point the link at another package",
    );
}

/// The job runs on every push: a link takes the package out of the repository, where cigen
/// can't hash it.
fn always_runs(link: &str, links: &dyn Fn(&FixtureRepo, &std::path::Path)) {
    let outside = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(outside.path().join("client-ts")).unwrap();
    std::fs::write(
        outside.path().join("client-ts/package.json"),
        "{\"name\": \"@scope/api\"}\n",
    )
    .unwrap();
    let repo = fixture(link);
    // The fixture's links are replaced by the case's own.
    std::fs::remove_file(repo.path().join("web/packages/client-ts")).unwrap();
    links(&repo, outside.path());
    repo.generate();
    let mut sim = node_simulator(&repo);
    let sha = repo.commit("initial");
    for attempt in 0..2 {
        let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
        assert!(tests_ran(&run), "{link}: run {attempt} must run\n{run}");
    }
}

fn link_to(target: &std::path::Path, at: &std::path::Path) {
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(target, at).unwrap();
}

#[test]
fn a_link_that_leaves_the_repository_makes_the_job_always_run() {
    for spec in ["link:packages/client-ts", "file:packages/client-ts"] {
        // An absolute link.
        always_runs(spec, &|repo, outside| {
            link_to(
                &outside.join("client-ts"),
                &repo.path().join("web/packages/client-ts"),
            );
        });
        // A relative one that climbs out.
        always_runs(spec, &|repo, outside| {
            let up = "../".repeat(repo.path().components().count() + 2);
            let target = format!("{up}{}", outside.join("client-ts").display());
            link_to(
                std::path::Path::new(&target),
                &repo.path().join("web/packages/client-ts"),
            );
        });
        // A link in the repository to one that leaves it.
        always_runs(spec, &|repo, outside| {
            link_to(&outside.join("client-ts"), &repo.path().join("ext"));
            link_to(
                std::path::Path::new("../../ext"),
                &repo.path().join("web/packages/client-ts"),
            );
        });
    }
}

#[test]
fn a_link_out_behind_another_link_makes_the_job_always_run() {
    // #481's review, case A: `web/vendor` leads to `../packages`, whose `client-ts` leaves.
    always_runs("file:vendor/client-ts", &|repo, outside| {
        std::fs::remove_dir_all(repo.path().join("packages/client-ts")).unwrap();
        link_to(
            &outside.join("client-ts"),
            &repo.path().join("packages/client-ts"),
        );
    });
    // Case B: the linked package's own `package.json` leaves.
    always_runs("link:packages/client-ts", &|repo, outside| {
        link_to(
            std::path::Path::new("../../packages/client-ts"),
            &repo.path().join("web/packages/client-ts"),
        );
        let manifest = repo.path().join("packages/client-ts/package.json");
        std::fs::remove_file(&manifest).unwrap();
        link_to(&outside.join("client-ts/package.json"), &manifest);
    });
}
