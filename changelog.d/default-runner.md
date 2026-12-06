### Config

- A workflow's `runs_on` (one runner label, or a list) is the GitHub runner of each of its jobs that names none of its
  own, in place of `ubuntu-latest`: a job with no `image:`, or a container image (which stays its container). A job
  with a runner label or an expression as its `image:`, or a `runs-on` in its `github:` block, keeps its own. The
  runner goes into the hash of each job that takes it, and only those, so changing it reruns them and no other job.
  Setting it at all reruns those jobs once, even to `ubuntu-latest`. A `runs_on` that looks like a container image,
  a macOS or Windows one that a container job takes (GitHub runs containers only on Linux), or one in a config
  without the GitHub provider is a config error (`invalid_workflow_runner`). On CircleCI it does nothing, with a
  `circleci_runs_on` warning. A `runs_on` can be an expression: each job that takes it states its platform with
  `runner_platform`, as a job does for its own expression `runs-on`.
- A container job whose runner is an expression (its own `runs-on`, or a workflow `runs_on`) may state
  `runner_platform`. Before, cigen took it as Linux on any architecture: it refused a stated platform, and the planner
  planned the job without hashing what the runner resolved to, so a move from an x64 runner to an arm64 one skipped it.
  Now, without `runner_platform`, the planner leaves it out, as it does any job on a runner it can't resolve. This
  covers a job's own `github: { container }` on an expression `runs-on` too: without `runner_platform` it leaves the
  plan (and so runs once), its generated scripts are written into the workflow instead of read from files, and with a
  `cigen_install` job and `inputs` it's a config error until it states `runner_platform`.
