---
name: java
description: Set up a JDK and cache Maven's downloads in a cigen job with `modules: [java]`. Use when a cigen job runs mvn, mvnw or java on a Maven project, instead of writing setup-java and cache steps by hand.
---

# The `java` module

Add `java` to the job's `modules:` instead of writing setup and cache steps:

```yaml
jobs:
  test:
    image: ubuntu-latest
    modules: [java]
    inputs: ['src/**', '*/src/**']
    steps:
      - run: ./mvnw --batch-mode verify
```

- Maven projects only, for now.
- Pin Java in `.java-version` (`21`), `.tool-versions` or `.sdkmanrc` rather than with `version:`. A loose Temurin
  version is fine: cigen resolves it to the newest release it takes in, and a new release reruns the job. For another
  distribution, set `distribution:` and pin at least `major.minor.patch`.
- Don't add `pom.xml`, `.mvn/`, `mvnw` or the version file to `inputs`: the module adds them. Declare the job's sources.
- Don't write `uses: actions/setup-java` or an `actions/cache` step for `~/.m2` beside the module.
- The cache leaves out each `groupId:artifactId` the project's poms build, and every SNAPSHOT, so a sibling module's old
  SNAPSHOT never stands in for this commit's. If the build installs artifacts no pom names (generated code, a test
  fixture), add their group to `exclude_groups`.
- A groupId or artifactId from a property works when a pom in the project defines the property in `<properties>`. One
  set only on the command line or in `.mvn/maven.config` is an error: write it out in the pom.
- For a project that isn't at the repository root, set `path:` to the directory holding the root pom.
- Leave `save_branch` unset to save from the repository's default branch.

Parameters: `version`, `distribution`, `cache`, `exclude_groups`, `path`, `save_branch`. An unknown parameter is an
error that names the closest one.
