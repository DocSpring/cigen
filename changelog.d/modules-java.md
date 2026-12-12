### Config

- A `java` module (`modules: [java]`) installs a JDK with `actions/setup-java` and caches Maven's local repository and
  the Maven wrapper's download, on GitHub Actions and CircleCI. The version comes from `.java-version`,
  `.tool-versions` or `.sdkmanrc`, and files that disagree are an error naming each one. A loose Temurin version
  (`21`) resolves to the newest release it takes in, so a new release reruns the job.
- The `java` module leaves the project's own groupIds out of the cached repository. cigen reads them from the root pom
  and its modules, so a sibling module's old SNAPSHOT never stands in for the commit's. `exclude_groups` adds more. A
  groupId from a property is read when a pom in the project defines the property. Otherwise it's an error rather
  than a guess.
- Every `pom.xml`, `.mvn/**`, `mvnw` and the version files are the module's inputs, so a changed pom reruns the job.
