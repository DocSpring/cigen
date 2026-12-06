### Config

- A workflow's `triggers:` says what starts it (`pushes`, `tags`, `pull_requests`, `schedules` and `manual`), with
  GitHub's filter patterns, `!` exclusions in order included. On GitHub Actions it becomes the workflow's `on:`;
  setting `on:` in the workflow's `github:` block as well is an error, and so is a pattern or cron that isn't valid
  (`invalid_triggers`). CircleCI doesn't render it yet, so a config that generates CircleCI with it is an error.
  `cigen validate` and `cigen generate` warn when a `skip: planner` workflow's triggers leave out pull requests, since
  its `cigen_gate` check would then never report on one (#36).
