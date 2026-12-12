### Commands

- `cigen generate`, `cigen plan` and `cigen explain` are much faster on a large Maven project. The `java` module parsed
  every pom again for each job that listed it, and each pom's parents again for every module below them. A local
  `cigen plan` also asked git about every pom once per job. On Keycloak (183 poms, 72 jobs), generate went from 148 to
  40 seconds, plan from over 30 minutes to 49 seconds, and explaining one job from 199 to 13 seconds.
