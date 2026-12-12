### Commands

- `cigen plan --circleci-continue` takes `--restores <job>=<need>`, as `--github-decide` does: a passed need whose
  `artifacts:` a running job restores may leave the pipeline. CircleCI's generated config doesn't pass it yet.
