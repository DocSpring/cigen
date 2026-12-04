//! The `playwright` module end to end: a job that uses it installs nothing when it skips,
//! reruns when a file the module contributes or its parameters change, and keeps the system
//! packages' `.deb` files in a cache that only `main` writes.

mod support;

use cigen_mockci::{Event, RunReport, Simulator};
use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

const DEPS_STEP: &str = "Install Playwright's system packages";
const BROWSERS_STEP: &str = "Install Playwright's browsers";
const SAVE_STEP: &str = "Save Playwright's system packages";

/// A pnpm project at the root that depends on Playwright, tested with `modules: [node,
/// playwright]`. The lockfile says which Playwright is installed.
fn playwright_fixture(params: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!(
                "modules:\n  - node\n  - playwright: {{ {params} }}\ninputs: \"src/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: pnpm exec playwright test\n"
            ),
        )
        .write(".nvmrc", "22\n")
        .write(
            "package.json",
            "{\"packageManager\": \"pnpm@9.15.0\", \"devDependencies\": {\"@playwright/test\": \"1.49.0\"}}\n",
        )
        .write(
            "pnpm-lock.yaml",
            "lockfileVersion: '9.0'\n# @playwright/test@1.49.0\n",
        )
        .write("playwright.config.ts", "export default {};\n")
        .write("debs.txt", MIRROR)
        .write("src/index.js", "export const one = 1;\n")
        .generate();
    repo
}

/// The fake mirror: `debs.txt` lists `<package> <version>` lines, the packages `install-deps`
/// installs.
const MIRROR: &str = "libnss3 3.98\n";

/// mockci runs steps on the host, so pnpm, sudo and dpkg are fakes. The fake `install-deps`
/// "downloads" each package `debs.txt` lists into apt's archive directory, as the module's apt
/// configuration names it, unless that `.deb` is already there, and records it as installed.
const PNPM: &str = r#"case "$*" in
  "exec playwright --version")
    echo "Version $(sed -n 's/.*@playwright\/test@//p' pnpm-lock.yaml)" ;;
  "exec playwright install-deps "*)
    debs=$(sed -n 's/^Dir::Cache::Archives "\([^"]*\)".*/\1/p' "$HOME/etc/90cigen-playwright-debs")
    while read -r package version; do
      deb="$debs/${package}_$version.deb"
      if [ -f "$deb" ]; then
        echo "reused $package $version"
      else
        printf 'Package: %s\nVersion: %s\n' "$package" "$version" > "$deb"
        echo "downloaded $package $version"
      fi
      echo "$package $version" >> "$HOME/installed"
    done < debs.txt ;;
  "exec playwright test") ls "$HOME/.cache/playwright-debs" 2>/dev/null || true ;;
  *) echo "pnpm $*" ;;
esac
"#;

fn playwright_simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = simulator(repo);
    sim.stub_action("pnpm/action-setup", [])
        .stub_action("actions/setup-node", [])
        .provide_command("pnpm", PNPM)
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
        // A runner user, whatever user runs the tests (CI's container is root), so apt goes
        // through the fake `sudo`.
        .provide_command("id", "case \"$1\" in -u | -g) echo 1001 ;; *) echo uid=1001 ;; esac\n")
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

fn pr(sha: &str) -> Event {
    Event::PullRequest {
        number: 1,
        head: "feature".into(),
        base: "main".into(),
        sha: sha.into(),
    }
}

fn deps_log(run: &RunReport) -> String {
    run.job("test").step(DEPS_STEP).log.clone()
}

/// The cache events for the `.deb` cache, as `action:result`.
fn deb_cache_events(run: &RunReport) -> Vec<String> {
    run.job("test")
        .cache_events
        .iter()
        .filter(|event| event.key.starts_with("playwright-debs-"))
        .map(|event| format!("{}:{}", event.action, event.result))
        .collect()
}

#[test]
fn the_module_installs_only_when_the_job_runs() {
    let repo = playwright_fixture("");
    let mut sim = playwright_simulator(&repo);
    let sha = repo.commit("initial");

    let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(tests_ran(&first));
    assert!(deps_log(&first).contains("downloaded libnss3"), "{first}");
    let browsers = &first.job("test").step(BROWSERS_STEP).log;
    assert!(
        browsers.contains("pnpm exec playwright install chromium"),
        "{first}"
    );

    let second = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(!tests_ran(&second));
    let job = second.job("test");
    assert!(
        !job.ran(DEPS_STEP) && !job.ran(BROWSERS_STEP),
        "a skipped job installs nothing\n{second}"
    );
}

#[test]
fn only_main_saves_the_deb_cache_and_other_branches_read_it() {
    let repo = playwright_fixture("");
    let mut sim = playwright_simulator(&repo);
    let base = repo.commit("initial");

    // A pull request before main has a cache downloads, and doesn't save.
    repo.switch("feature", true);
    repo.write("src/index.js", "export const one = 2;\n");
    let early = repo.commit("feature change");
    let run = sim.run(WORKFLOW, &pr(&early)).unwrap();
    assert!(tests_ran(&run));
    assert!(deps_log(&run).contains("downloaded libnss3"), "{run}");
    assert!(!run.job("test").ran(SAVE_STEP), "{run}");
    assert_eq!(deb_cache_events(&run), ["restore:miss"], "{run}");

    // Main downloads and saves.
    repo.switch("main", false);
    let run = sim.run(WORKFLOW, &push(&base)).unwrap();
    assert!(deps_log(&run).contains("downloaded libnss3"), "{run}");
    assert_eq!(
        deb_cache_events(&run),
        ["restore:miss", "save:saved"],
        "{run}"
    );

    // A pull request now reads main's packages and still saves nothing.
    repo.switch("feature", false);
    repo.write("src/index.js", "export const one = 3;\n");
    let later = repo.commit("another feature change");
    let run = sim.run(WORKFLOW, &pr(&later)).unwrap();
    assert!(deps_log(&run).contains("reused libnss3"), "{run}");
    assert!(!run.job("test").ran(SAVE_STEP), "{run}");
    assert_eq!(deb_cache_events(&run), ["restore:partial"], "{run}");

    // Main with the same packages saves nothing new.
    repo.switch("main", false);
    repo.write("src/index.js", "export const one = 4;\n");
    let next = repo.commit("main change");
    let run = sim.run(WORKFLOW, &push(&next)).unwrap();
    assert!(deps_log(&run).contains("reused libnss3"), "{run}");
    assert!(!run.job("test").ran(SAVE_STEP), "{run}");
    assert_eq!(deb_cache_events(&run), ["restore:partial"], "{run}");

    // The mirror moves on with Playwright unchanged: main saves the new set, and the next run
    // on main reuses it instead of downloading again.
    repo.write("debs.txt", "libnss3 3.99\n");
    repo.write("src/index.js", "export const one = 5;\n");
    let moved = repo.commit("the mirror moved");
    let run = sim.run(WORKFLOW, &push(&moved)).unwrap();
    assert!(deps_log(&run).contains("downloaded libnss3 3.99"), "{run}");
    assert_eq!(
        deb_cache_events(&run),
        ["restore:partial", "save:saved"],
        "{run}"
    );
    repo.write("src/index.js", "export const one = 6;\n");
    let after = repo.commit("main change");
    let run = sim.run(WORKFLOW, &push(&after)).unwrap();
    assert!(deps_log(&run).contains("reused libnss3 3.99"), "{run}");
    assert_eq!(deb_cache_events(&run), ["restore:partial"], "{run}");
}

#[test]
fn a_deb_for_a_package_not_installed_is_pruned_before_saving() {
    let repo = playwright_fixture("");
    let mut sim = playwright_simulator(&repo);
    let base = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&base)).unwrap()));

    // The mirror replaces 3.98 with 3.99: the restored 3.98 isn't installed, so it's pruned.
    repo.write("debs.txt", "libnss3 3.99\n");
    repo.write("src/index.js", "export const one = 2;\n");
    let moved = repo.commit("the mirror moved");
    let run = sim.run(WORKFLOW, &push(&moved)).unwrap();
    let listed = &run.job("test").step("Run tests").log;
    assert!(listed.contains("libnss3_3.99.deb"), "{run}");
    assert!(!listed.contains("libnss3_3.98.deb"), "{run}");
    assert!(!listed.contains("partial"), "{run}");
}

#[test]
fn changing_a_file_the_module_contributes_reruns_the_job() {
    // None of these is in the job's `inputs`.
    for (path, contents) in [
        ("playwright.config.ts", "export default { retries: 2 };\n"),
        (
            "pnpm-lock.yaml",
            "lockfileVersion: '9.0'\n# @playwright/test@1.50.0\n",
        ),
        (
            "package.json",
            "{\"packageManager\": \"pnpm@9.15.0\", \"devDependencies\": {\"@playwright/test\": \"1.50.0\"}}\n",
        ),
    ] {
        let repo = playwright_fixture("");
        let mut sim = playwright_simulator(&repo);
        let sha = repo.commit("initial");
        assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
        assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));

        repo.write(path, contents);
        let changed = repo.commit(&format!("change {path}"));
        let run = sim.run(WORKFLOW, &push(&changed)).unwrap();
        assert!(
            tests_ran(&run),
            "changing {path} should rerun the job\n{run}"
        );
    }
}

#[test]
fn changing_the_modules_parameters_reruns_the_job() {
    let repo = playwright_fixture("");
    let mut sim = playwright_simulator(&repo);
    let sha = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));

    for params in ["browsers: [chromium, firefox]", "deb_cache: false"] {
        let repo_params = playwright_fixture(params);
        let mut sim = playwright_simulator(&repo_params);
        let base = repo_params.commit("initial");
        let first = sim.run(WORKFLOW, &push(&base)).unwrap();
        assert!(tests_ran(&first), "{params}\n{first}");
        assert!(!tests_ran(&sim.run(WORKFLOW, &push(&base)).unwrap()));
    }

    // The same repository, with only the parameters changed, reruns.
    repo.write(
        ".cigen/workflows/ci/jobs/test.yml",
        "modules:\n  - node\n  - playwright: { browsers: [firefox] }\ninputs: \"src/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: pnpm exec playwright test\n",
    )
    .generate();
    let changed = repo.commit("install firefox instead");
    let run = sim.run(WORKFLOW, &push(&changed)).unwrap();
    assert!(tests_ran(&run), "{run}");
    let browsers = &run.job("test").step(BROWSERS_STEP).log;
    assert!(
        browsers.contains("pnpm exec playwright install firefox"),
        "{run}"
    );
}
