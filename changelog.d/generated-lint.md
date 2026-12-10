### GitHub Actions

- The workflows cigen generates pass actionlint with ShellCheck, and zizmor's `template-injection` check, even under its
  `pedantic` persona. A value from a GitHub expression now reaches a generated `run:` script through the step's `env:`
  or a variable the runner sets, never pasted into the script: in the planner's plan step, the services module's
  "Connect to the job's services" step, the Playwright module's prune step, and the S3 pass store's repository id
  (`$GITHUB_REPOSITORY_ID`). The services and Ruby modules write `$GITHUB_ENV` and `$GITHUB_OUTPUT` in one group each, and a plan
  reason that names a key is quoted so ShellCheck doesn't read it as a command. The services, Ruby, Go and Playwright
  modules' steps change, so each job that uses one runs once.
- Released actionlint (1.7.12) still reports a service container's `command` as an unknown key, though GitHub runs it.
  The docs say how to ignore that one error until an actionlint release includes its fix.
