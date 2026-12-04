//! The `playwright` module's mockci fixture: a pnpm project tested with `modules: [node,
//! playwright]`, and fakes for pnpm, sudo, id and dpkg, since mockci runs steps on the host.

use super::fixture_repo::FixtureRepo;
use super::skip::simulator;
use cigen_mockci::{Event, RunReport, Simulator};

pub const DEPS_STEP: &str = "Install Playwright's system packages";
pub const BROWSERS_STEP: &str = "Install Playwright's browsers";
pub const SAVE_STEP: &str = "Save Playwright's system packages";

/// A pnpm project at the root that depends on Playwright, tested with `modules: [node,
/// playwright]`. The lockfile says which Playwright is installed.
pub fn playwright_fixture(params: &str) -> FixtureRepo {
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
/// installs. `debs-<browsers>.txt` (`debs-webkit.txt`), when there is one, lists them for
/// those browsers instead.
pub const MIRROR: &str = "libnss3 3.98\n";

/// mockci runs steps on the host, so pnpm, sudo and dpkg are fakes. The fake `install-deps`
/// "downloads" each package `debs.txt` lists into apt's archive directory, as the module's apt
/// configuration names it, unless that `.deb` is already there, and records it as installed.
const PNPM: &str = r#"case "$*" in
  "exec playwright --version")
    echo "Version $(sed -n 's/.*@playwright\/test@//p' pnpm-lock.yaml)" ;;
  "exec playwright install-deps "*)
    shift 3
    list="debs-$(echo "$@" | tr ' ' '-').txt"
    [ -f "$list" ] || list=debs.txt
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
    done < "$list" ;;
  "exec playwright test") ls "$HOME/.cache/playwright-debs" 2>/dev/null || true ;;
  *) echo "pnpm $*" ;;
esac
"#;

pub fn playwright_simulator(repo: &FixtureRepo) -> Simulator {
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

pub fn pr(sha: &str) -> Event {
    Event::PullRequest {
        number: 1,
        head: "feature".into(),
        base: "main".into(),
        sha: sha.into(),
    }
}

/// The log of `job`'s step that installs the system packages.
pub fn deps_log(run: &RunReport, job: &str) -> String {
    run.job(job).step(DEPS_STEP).log.clone()
}

/// `job`'s events for the `.deb` cache, as `action:result`.
pub fn deb_cache_events(run: &RunReport, job: &str) -> Vec<String> {
    run.job(job)
        .cache_events
        .iter()
        .filter(|event| event.key.starts_with("playwright-debs-"))
        .map(|event| format!("{}:{}", event.action, event.result))
        .collect()
}
