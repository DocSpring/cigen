### Config

- A `java` module (`modules: [java]`) installs a JDK with `actions/setup-java` and caches Maven's local repository and
  the Maven wrapper's download, on GitHub Actions and CircleCI. The version comes from `.java-version`,
  `.tool-versions` or `.sdkmanrc`, and files that disagree are an error naming each one. A loose Temurin version
  (`21`) resolves to the newest release it takes in, so a new release reruns the job.
- The `java` module leaves each of the project's own artifacts (`groupId:artifactId`) out of the cached repository.
  cigen reads them from the root pom and its modules, so a sibling module's old SNAPSHOT never stands in for the
  commit's. A dependency that shares the project's groupId stays cached. `exclude_groups` leaves out whole groups. A
  groupId or artifactId from a property is read when a pom in the project defines the property. Otherwise it's an
  error rather than a guess. Third-party SNAPSHOTs and Maven's download markers never go into the cache.
- Every `pom.xml`, the parent poms above `path`, `.mvn/**` in `path` and the folders above it, a settings file
  `.mvn/maven.config` names, `mvnw` and the version files are the module's inputs, so a changed pom reruns the job.
