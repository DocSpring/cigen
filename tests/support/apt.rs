//! The `apt` module's mockci fixture: a job that installs packages with `modules: [apt]`, and
//! fakes for sudo, id, apt-get and dpkg, since mockci runs steps on the host.

use super::fixture_repo::FixtureRepo;
use super::skip::simulator;
use cigen_mockci::{RunReport, Simulator};

pub const INSTALL_STEP: &str = "Install system packages";
pub const SAVE_STEP: &str = "Save system packages";

/// A project whose `test` job installs `packages` (a YAML list) with the apt module, on
/// `provider`, and lists apt's `.deb` folder in its test step. `mirror.txt` is the fake
/// mirror: `<package> <version>` lines.
pub fn apt_fixture(provider: &str, packages: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &format!("provider: {provider}\n"))
        .write(".cigen/workflows/ci/jobs/test.yml", &apt_job(packages))
        .write("mirror.txt", "libfoo-dev 1.0\nxvfb 21.1\n")
        .write("src/main.sh", "echo main\n")
        .generate();
    repo
}

/// The `test` job, installing `packages`.
pub fn apt_job(packages: &str) -> String {
    format!(
        "modules:\n  - apt: {{ packages: {packages} }}\ninputs: \"src/**\"\nsteps:\n  - run:\n      \
         name: Run tests\n      command: ls \"$HOME/.cache/cigen-apt-debs\" 2>/dev/null || true\n    \
         trust_inputs: lists the cache folder, outside the project\n"
    )
}

/// A fake `apt-get`. `update` does nothing. `install -y <packages>` "downloads" each package
/// into apt's archive directory, as the module's apt configuration names it, at the version
/// `mirror.txt` gives or the one pinned, unless that `.deb` is there already, and records it as
/// installed. A package the mirror doesn't have fails, as apt does.
pub const APT_GET: &str = r#"case "$1" in
  update) echo "apt-get update" ;;
  install)
    shift
    [ "$1" = -y ] && shift
    conf="$HOME/etc/90cigen-apt-debs"
    debs=
    if [ -f "$conf" ]; then
      debs=$(sed -n 's/^Dir::Cache::Archives "\([^"]*\)".*/\1/p' "$conf")
    fi
    for spec in "$@"; do
      package=${spec%%=*}
      version=$(sed -n "s/^$package //p" mirror.txt)
      case "$spec" in *=*) version=${spec#*=} ;; esac
      if [ -z "$version" ]; then
        echo "E: Unable to locate package $package" >&2
        exit 100
      fi
      if [ -z "$debs" ]; then
        echo "downloaded $package $version"
      elif [ -f "$debs/${package}_$version.deb" ]; then
        echo "reused $package $version"
      else
        printf 'Package: %s\nVersion: %s\n' "$package" "$version" > "$debs/${package}_$version.deb"
        echo "downloaded $package $version"
      fi
      echo "$package $version" >> "$HOME/installed"
    done ;;
  *) echo "unexpected: apt-get $*" >&2; exit 1 ;;
esac
"#;

/// A fake `sudo`: writes and removes apt configuration under `$HOME/etc`, and runs `env` and
/// `apt-get` as themselves.
pub const SUDO: &str = r#"case "$1" in
  tee) mkdir -p "$HOME/etc"; cat > "$HOME/etc/$(basename "$2")" ;;
  rm) shift 2; for file in "$@"; do rm -f "$HOME/etc/$(basename "$file")"; done ;;
  chown) ;;
  env | apt-get) "$@" ;;
  *) echo "unexpected: sudo $*" >&2; exit 1 ;;
esac
"#;

pub fn apt_simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = simulator(repo);
    provide_apt(&mut sim);
    sim
}

/// The fakes, on a simulator that may have others.
pub fn provide_apt(sim: &mut Simulator) {
    sim.provide_command("apt-get", APT_GET)
        .unwrap()
        .provide_command("sudo", SUDO)
        .unwrap()
        // A runner user, whatever user runs the tests (CI's container is root), so apt goes
        // through the fake `sudo`.
        .provide_command("id", "case \"$1\" in -u | -g) echo 1001 ;; *) echo uid=1001 ;; esac\n")
        .unwrap()
        .provide_command("dpkg-deb", "sed -n \"s/^$3: //p\" \"$2\"\n")
        .unwrap()
        .provide_command(
            "dpkg-query",
            "package=$(eval echo \"\\${$#}\")\nsed -n \"s/^$package //p\" \"$HOME/installed\" 2>/dev/null | tail -n 1\n",
        )
        .unwrap();
}

/// The log of `job`'s install step.
pub fn install_log(run: &RunReport, job: &str) -> String {
    run.job(job).step(INSTALL_STEP).log.clone()
}

/// `job`'s events for apt's `.deb` cache, as `action:result`.
pub fn apt_cache_events(run: &RunReport, job: &str) -> Vec<String> {
    run.job(job)
        .cache_events
        .iter()
        .filter(|event| event.key.starts_with("apt-debs-"))
        .map(|event| format!("{}:{}", event.action, event.result))
        .collect()
}
