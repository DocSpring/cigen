### Config

- A workflow's `runs_on` (one runner label, or a list) is the GitHub runner of each of its jobs that names none of its
  own, in place of `ubuntu-latest`: a job with no `image:`, or a container image (which stays its container). A job
  with a runner label or an expression as its `image:`, or a `runs-on` in its `github:` block, keeps its own. The
  runner goes into the hash of each job that takes it, and only those, so changing it reruns them and no other job.
  Setting it at all reruns those jobs once, even to `ubuntu-latest`. A `runs_on` that looks like a container image,
  a macOS or Windows one that a container job takes (GitHub runs containers only on Linux), or one in a config
  without the GitHub provider is a config error (`invalid_workflow_runner`). On CircleCI it does nothing, with a
  `circleci_runs_on` warning.
