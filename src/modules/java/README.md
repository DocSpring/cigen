# `java` module

Installs a JDK and caches Maven's local repository and the Maven wrapper's download. The project's own artifacts never
go into the cache. Maven only, for now: Gradle and sbt projects set Java up by hand.

```yaml
jobs:
  test:
    image: ubuntu-latest
    modules: [java]
    inputs: ['src/**', '*/src/**']
    steps:
      - run: ./mvnw --batch-mode verify
```

## Parameters

| Parameter        | Default                                                                                                            | Meaning                                                                                                                                                                                  |
| ---------------- | ------------------------------------------------------------------------------------------------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `version`        | what `.java-version`, `.tool-versions` or `.sdkmanrc` in `path` or the nearest folder above it says, else an error | a Java version: a feature release (`21`), a line (`21.0`, `21.0.5`) or a release with its build (`21.0.5+11`); version files beside it must name the same version                        |
| `distribution`   | the one the version file names (`java=21-tem`, `java temurin-21`), else `temurin`                                  | the JDK distribution setup-java installs (`temurin`, `zulu`, `corretto`, ...); cigen resolves loose versions for `temurin` only                                                          |
| `cache`          | `true`                                                                                                             | cache Maven's local repository (`~/.m2/repository`), the wrapper's Maven (`~/.m2/wrapper/dists`) and, on GitHub, the JDK                                                                 |
| `exclude_groups` | `[]`                                                                                                               | more groupIds to leave out of the cached repository, beside the ones the project's poms build                                                                                            |
| `path`           | `.`                                                                                                                | the directory holding the root `pom.xml`                                                                                                                                                 |
| `save_branch`    | the repository's default branch on GitHub, `main` on CircleCI                                                      | on GitHub, the only branch that saves the caches, which other branches restore; on CircleCI, the only branch whose saves other branches restore. `"*"`: every branch saves (GitHub only) |

- The version files are `.java-version`, the `java` line of `.tool-versions` and the `java=` line of `.sdkmanrc`, the
  three that `actions/setup-java` reads. cigen reads them in `path`, else in the nearest folder above it that has one.
  Files in one folder that name different versions are an error naming each file, and so is a `version:` that doesn't
  match them. An asdf vendor (`java temurin-21.0.5+11`) or an SDKMAN suffix (`java=21.0.5-tem`) names the distribution,
  which must match `distribution:` if that's set.
- A Temurin version that isn't a release with its build (`21`, `21.0`, `21.0.5`) floats. The job's hash covers the
  newest GA release it takes in, from the Adoptium API that setup-java installs Temurin from, and the job installs that
  release. When Temurin 21.0.14 ships, a job on `21` reruns and installs it. Other distributions have no release list
  cigen reads, so they need at least `major.minor.patch` (`21.0.5`), which is hashed as written. setup-java installs the
  newest build of that patch, so a vendor's respin of it (Corretto `21.0.5.11.1` to `21.0.5.11.2`) is installed without
  rerunning a job that skipped. Ranges, `latest`, early-access builds and the old notation (`1.8`) are refused.
- The project's own artifacts come from its poms. cigen reads the root `pom.xml` in `path` and every module it lists, in
  `<modules>`, Maven 4's `<subprojects>` and `<profiles>`, and each module's own modules in turn. Each pom's
  `groupId:artifactId` is left out, never its whole group, since a project often shares its groupId with dependencies it
  doesn't build. A pom without a `<groupId>` takes its `<parent>`'s. `exclude_groups` leaves out whole groups, such as
  one the build generates.
- A groupId or artifactId written with a property (`${base.group}`) is read when the pom or a parent pom in the project
  defines that property literally in `<properties>`. cigen finds parents by `<relativePath>` (`../pom.xml` unless set),
  as Maven does. Properties in dependencies and plugins are never read: they don't name the project's own groups.
- A pom cigen can't follow is an error, not a guess: a groupId or artifactId from a property defined nowhere in the
  project (set on the command line or in `.mvn/maven.config`), a module path built from a property, a module whose pom
  isn't there, or XML cigen can't read. Leaving an artifact in the cache by mistake would make a build wrong, so cigen
  asks for the one-line fix instead.

## What it adds to a job

On GitHub Actions:

1. `actions/setup-java`, pinned to a commit, with `distribution` and the release the hash step resolved the version to.
   Without a hash step, or when the version couldn't be resolved (the hash is then used once, so the job runs), it gets
   the version as written, with `check-latest`. setup-java never reads the version file itself. With the cache,
   setup-java's JDK cache is on (`cache-jdk`), and `cache-read-only` holds it to the runs that save the module's caches.
2. With the cache, `actions/cache/restore` of `~/.m2/repository`, keyed by the OS, the architecture and a hash of every
   `pom.xml`, `.mvn/wrapper/maven-wrapper.properties` and `.mvn/extensions.xml` under `path` (setup-java's own key
   files), and of the parent poms and `.mvn/extensions.xml` above `path`. It falls back to the newest cache for the same
   OS and architecture.
3. A step that removes each of the project's artifacts from the restored repository (`org.example:core` is
   `~/.m2/repository/org/example/core`), so a sibling module's SNAPSHOT from an earlier commit can't stand in for the
   one this commit builds. It also removes every `*-SNAPSHOT` folder, `*.lastUpdated` file and
   `resolver-status.properties`. Maven checks a SNAPSHOT or a version range for updates once a day by the time in
   `resolver-status.properties`, so a third-party SNAPSHOT restored from a cache saved an hour earlier would stand in
   for the newer one a fresh runner downloads. Each artifact's `_remote.repositories` stays: it names the repository
   the artifact came from, and without it Maven would take a cached artifact as built on the runner.
4. With `.mvn/wrapper/maven-wrapper.properties` in `path`, `actions/cache/restore` of `~/.m2/wrapper/dists`, keyed by
   that file alone.
5. After the job's own steps, since Maven downloads while they run: the same removal, then `actions/cache/save` of the
   repository and of the wrapper's Maven, each when its restore missed. They save only on a `push`, `workflow_dispatch`
   or `schedule` run of `save_branch` (unset, the repository's default branch), or the `closed` run of a pull request
   merged into it, as the `python` and `ruby` modules' caches do. `save_branch: "*"` (quoted) lets every branch save,
   still never under `pull_request_target`, `issue_comment` or `workflow_run`. setup-java's own Maven cache saves on
   every ref and saves the project's artifacts too, so the module doesn't use it.

On a GitHub runner, outside a container, steps 1 to 4 run inside one local action, `.github/cigen/java-restore`, and
step 5 inside another, `.github/cigen/java-save`. `cigen generate` writes both, and the removal's script,
`.github/cigen/steps/java-clean-<digest>.sh`. The job passes in what differs between jobs, so it carries two steps. The
job checks each file's SHA-256 right after its checkout, and the actions' digest is in the job's hash. A container job
carries the steps themselves.

On CircleCI the job's image provides the JDK, and its tag is hashed like any image's. cigen still needs a version (from
`version:` or a version file) and checks that the files agree, so the same config generates for GitHub too; the CircleCI
steps don't use it. The module adds a step that writes a checksum of the same key files to `/tmp/cigen/java/maven-key`,
then `restore_cache` of the repository (this branch's save, else `save_branch`'s for the same files, else
`save_branch`'s newest), the removal step, and after the job's steps the removal again and `save_cache` under the
branch's own key. The wrapper's Maven is cached the same way, keyed by its settings.

## Inputs

The module adds every `pom.xml` under `path` (and a module's pom with another name), each parent pom in the repository
that one of them inherits from through `<relativePath>` (`../pom.xml` unless set), `mvnw` and `mvnw.cmd`, and the
version files in `path` and in each folder above it. It adds `.mvn/**` (the wrapper, `maven.config`, `jvm.config`,
`extensions.xml`) in `path` and in each folder above it, since Maven reads the nearest `.mvn` up from where it runs. A
settings or toolchains file that `.mvn/maven.config` names (`-s ci/settings.xml`, `--settings=...`) is an input too,
read from both `path` and the folder holding `.mvn`, or from `${maven.multiModuleProjectDirectory}`. A file named there
with another property is an error. The module's resolved parameters, its steps and the Temurin release its version
resolves to go into the job's hash, so a changed pom reruns the job.

Not covered: Maven's user settings (`~/.m2/settings.xml`, outside the repository), a local repository moved with
`-Dmaven.repo.local` or `localRepository` (the cache then saves nothing useful), and subprojects Maven 4 infers from
folders (a `pom` packaging with no `<subprojects>`): only listed modules are read. `cigen replay` hashes the Temurin
version by name, without resolving it.
