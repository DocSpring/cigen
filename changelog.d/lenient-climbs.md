### Skipping

- A download into `$RUNNER_WORKSPACE`, `${{ runner.workspace }}`, `$(dirname "$GITHUB_WORKSPACE")` or
  `$(realpath ..)` makes the job always run, even with `strict_inputs: false`. So does a download after a `cd` above
  the workspace root (`cd .. && curl -o x URL`). Before, the step was set aside and the job could skip after what the
  URL served changed.
