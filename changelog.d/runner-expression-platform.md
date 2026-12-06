### Skipping

- A job whose GitHub `runs-on` is an expression cigen can't resolve, such as a repository variable with a fallback
  (`${{ fromJSON(vars.RUNNER || '"ubuntu-latest"') }}`), can state its platform with `runner_platform: linux-x64`
  (`linux`, `macos` or `windows`, optionally with `-x64` or `-arm64`). The planner then plans it, it can take
  `cigen_install`'s build, and replay counts it as skipping, as for a label naming that platform. Before, such a job ran
  on every commit, and so did every job it needs. Changing it reruns the job, and so does a runner the planner can
  evaluate (one reading `github`, `vars` or `inputs`) that resolves to another value. One that reads GitHub's `matrix`,
  `needs` or `env` leaves the job unplanned and is hashed as unresolved. A runner that reads `vars` is refused when a
  job whose hash covers it has a GitHub `environment`, whose variables replace the repository's. The job's first step
  fails it on a runner of another platform. On a job whose runner cigen can tell, or a container job stating another OS
  than Linux, it's an error. `cigen hash`, `cigen explain` and `cigen plan --github-hashes` take the resolved runner as
  `--runs-on <job>=<value>`.
