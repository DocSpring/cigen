//! The `playwright` module end to end on CircleCI, in mockci: a new Playwright reruns the job and
//! never restores the other version's browsers, the system packages come from the `.deb` cache
//! once one run has saved it, and a feature branch never restores another feature branch's
//! caches, only its own and `save_branch`'s.

use crate::support;

use cigen_mockci::{Event, Outcome, PipelineReport, Simulator};
use support::fixture_repo::FixtureRepo;
use support::skip::simulator;

const BROWSERS: &str = "Install Playwright's browsers";
const DEPS: &str = "Install Playwright's system packages";

fn job(params: &str) -> String {
    format!(
        "image: cimg/node:22.12.0\nmodules:\n  - node: {{ install: false, cache: false, package_manager: npm }}\n  - playwright: {{ {params} }}\ninputs: \"src/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: npx --no -- playwright test\n"
    )
}

/// An npm project that depends on Playwright `version`, as its lockfile pins it.
fn lockfile(version: &str) -> String {
    format!(
        "{{\"lockfileVersion\": 3, \"packages\": {{\"node_modules/@playwright/test\": {{\"version\": \"{version}\"}}}}}}\n"
    )
}

fn fixture(params: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: circleci\n")
        .write(".cigen/workflows/ci/jobs/test.yml", &job(params))
        .write(".nvmrc", "22\n")
        .write(
            "package.json",
            "{\"devDependencies\": {\"@playwright/test\": \"1.49.0\"}}\n",
        )
        .write("package-lock.json", &lockfile("1.49.0"))
        .write("debs.txt", "libnss3 3.98\n")
        .write("src/index.js", "export const one = 1;\n")
        .generate();
    repo
}

/// mockci runs steps on the host, so npx, sudo, id and dpkg are fakes. `playwright install`
/// says which Playwright's browsers it found in the cache directory, then puts its own there;
/// `install-deps` "downloads" each package `debs.txt` lists into apt's archive directory, unless
/// that `.deb` is there already, and records it as installed.
const NPX: &str = r#"shift 2
version=$(sed -n 's/.*"version": "\([^"]*\)".*/\1/p' package-lock.json)
browsers="$HOME/.cache/ms-playwright"
case "$*" in
  "playwright --version") echo "Version $version" ;;
  "playwright install-deps "*)
    debs=$(sed -n 's/^Dir::Cache::Archives "\([^"]*\)".*/\1/p' "$HOME/etc/90cigen-playwright-debs")
    while read -r package pinned; do
      deb="$debs/${package}_$pinned.deb"
      if [ -f "$deb" ]; then
        echo "reused $package $pinned"
      else
        printf 'Package: %s\nVersion: %s\n' "$package" "$pinned" > "$deb"
        echo "downloaded $package $pinned"
      fi
      echo "$package $pinned" >> "$HOME/installed"
    done < debs.txt ;;
  "playwright install "*)
    if [ -f "$browsers/build" ]; then echo "browsers restored: $(cat "$browsers/build")"; fi
    mkdir -p "$browsers"
    echo "playwright $version" > "$browsers/build"
    echo "npx $*" ;;
  *) echo "npx $*" ;;
esac
"#;

fn playwright_simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = simulator(repo);
    sim.provide_command("npx", NPX)
        .unwrap()
        .provide_command(
            "sudo",
            r#"case "$1" in
  tee) mkdir -p "$HOME/etc"; cat > "$HOME/etc/$(basename "$2")" ;;
  rm) shift 2; for file in "$@"; do rm -f "$HOME/etc/$(basename "$file")"; done ;;
  chown) ;;
  *) echo "unexpected: sudo $*" >&2; exit 1 ;;
esac
"#,
        )
        .unwrap()
        .provide_command("id", "case \"$1\" in -u | -g) echo 3434 ;; *) echo uid=3434 ;; esac\n")
        .unwrap()
        .provide_command("dpkg-deb", "sed -n \"s/^$3: //p\" \"$2\"\n")
        .unwrap()
        .provide_command(
            "dpkg-query",
            "package=$(eval echo \"\\${$#}\")\nsed -n \"s/^$package //p\" \"$HOME/installed\" 2>/dev/null\n",
        )
        .unwrap();
    sim
}

fn run_on(sim: &mut Simulator, branch: &str, sha: &str) -> PipelineReport {
    let event = Event::Push {
        branch: branch.into(),
        sha: sha.into(),
    };
    let report = sim.run_circleci(&event).expect("run the pipeline");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Success,
        "{report}"
    );
    report
}

fn log(report: &PipelineReport, step: &str) -> String {
    report.job("test").step(step).log.clone()
}

#[test]
fn circleci_reruns_on_a_new_playwright_and_never_restores_its_browsers() {
    let repo = fixture("");
    let mut sim = playwright_simulator(&repo);
    let first = repo.commit("initial");

    let report = run_on(&mut sim, "main", &first);
    assert!(report.ran("test"), "{report}");
    assert!(!log(&report, BROWSERS).contains("restored"), "{report}");
    assert!(
        log(&report, DEPS).contains("downloaded libnss3"),
        "{report}"
    );

    let report = run_on(&mut sim, "main", &first);
    assert!(!report.ran("test"), "an unchanged job skips\n{report}");

    // A source change reruns the job with the same Playwright: both caches restore.
    repo.write("src/index.js", "export const one = 2;\n");
    let changed = repo.commit("change src");
    let report = run_on(&mut sim, "main", &changed);
    assert!(report.ran("test"), "{report}");
    assert!(
        log(&report, BROWSERS).contains("browsers restored: playwright 1.49.0"),
        "{report}"
    );
    assert!(log(&report, DEPS).contains("reused libnss3"), "{report}");

    // Only the lockfile moves: the job's inputs don't name it, the module does.
    repo.write("package-lock.json", &lockfile("1.50.0"));
    let newer = repo.commit("Playwright 1.50.0");
    let report = run_on(&mut sim, "main", &newer);
    assert!(
        report.ran("test"),
        "a new Playwright must rerun the job\n{report}"
    );
    assert!(
        !log(&report, BROWSERS).contains("restored"),
        "browsers for 1.49.0 must not restore for 1.50.0\n{report}"
    );
    // The system packages don't follow Playwright's version, so they still come from the cache.
    assert!(log(&report, DEPS).contains("reused libnss3"), "{report}");
}

#[test]
fn circleci_never_restores_another_feature_branchs_caches() {
    let repo = fixture("");
    let mut sim = playwright_simulator(&repo);
    let sha = repo.commit("initial");

    // One feature branch installs first, and saves under its own name.
    let report = run_on(&mut sim, "feature-a", &sha);
    assert!(report.ran("test"), "{report}");
    assert!(
        log(&report, DEPS).contains("downloaded libnss3"),
        "{report}"
    );

    // Another restores neither of its caches.
    let report = run_on(&mut sim, "feature-b", &sha);
    assert!(report.ran("test"), "{report}");
    assert!(!log(&report, BROWSERS).contains("restored"), "{report}");
    assert!(
        log(&report, DEPS).contains("downloaded libnss3"),
        "{report}"
    );

    // Once `main` has saved, a new branch restores `main`'s. Its change keeps it from reusing
    // `main`'s pass.
    run_on(&mut sim, "main", &sha);
    repo.write("src/index.js", "export const one = 3;\n");
    let changed = repo.commit("change src");
    let report = run_on(&mut sim, "feature-c", &changed);
    assert!(report.ran("test"), "{report}");
    assert!(
        log(&report, BROWSERS).contains("browsers restored: playwright 1.49.0"),
        "{report}"
    );
    assert!(log(&report, DEPS).contains("reused libnss3"), "{report}");
}

#[test]
fn circleci_without_the_deb_cache_installs_with_deps_and_saves_only_the_browsers() {
    let repo = fixture("deb_cache: false");
    let mut sim = playwright_simulator(&repo);
    let sha = repo.commit("initial");
    let report = run_on(&mut sim, "main", &sha);
    assert!(report.ran("test"), "{report}");
    assert!(
        log(&report, BROWSERS).contains("npx playwright install --with-deps chromium"),
        "{report}"
    );
    let job = report.job("test");
    assert!(!job.steps.iter().any(|step| step.name == DEPS), "{report}");
    assert!(
        job.cache_events
            .iter()
            .all(|event| !event.key.starts_with("playwright-debs-")),
        "{report}"
    );
}

/// An image that has the system packages already: apt downloads nothing, so no `.deb` is left.
/// The prune step must still pass (it runs `when: always`, so failing would fail the job), and
/// the save stores nothing.
#[test]
fn circleci_with_the_packages_in_the_image_passes_and_saves_no_deb_cache() {
    let repo = fixture("");
    repo.write("debs.txt", "");
    let mut sim = playwright_simulator(&repo);
    let sha = repo.commit("initial");
    let report = run_on(&mut sim, "main", &sha);
    assert_eq!(report.job("test").result, Outcome::Success, "{report}");
    let report = run_on(&mut sim, "main", &sha);
    assert!(!report.ran("test"), "a job that passed skips\n{report}");
    repo.write("src/index.js", "export const one = 2;\n");
    let changed = repo.commit("change src");
    let report = run_on(&mut sim, "main", &changed);
    let job = report.job("test");
    assert!(report.ran("test"), "{report}");
    assert_eq!(job.result, Outcome::Success, "{report}");
    let saves: Vec<&str> = job
        .cache_events
        .iter()
        .filter(|event| event.action == "save" && event.key.starts_with("playwright-debs-"))
        .map(|event| event.result.as_str())
        .collect();
    assert_eq!(saves, ["no-files"], "{report}");
}
