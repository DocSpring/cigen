### CircleCI

- Fixes "argument list too long" in the setup job's "Plan jobs" step on a project with many jobs. Each plan command
  listed every `after` edge as a flag, and CircleCI passes a step's command to bash as one argument, which Linux caps
  at 128 KiB. A project of about 150 jobs passed that. The job graph is now a generated file, `.circleci/graph.yml`,
  which `cigen plan --circleci-continue` reads with `--graph`, and `cigen generate --check` checks with the other
  configs. Commit it with them. The plan checks its SHA-256 (`--graph-sha256`), so a `graph.yml` that isn't the one
  the config was generated with runs every job.
