### Skipping

- Inside a local action (`uses: ./path`), `$GITHUB_ACTION_PATH` and `${{ github.action_path }}` are read as that
  action's own directory, a nested action's included, so a job using one can skip. `run: $GITHUB_ACTION_PATH/script.sh`
  run as the command (with no shebang, and an input handed to it through the step's `env:`) hashes the script; a `..`
  under it hashes the file it reaches elsewhere in the repository (`sh "$GITHUB_ACTION_PATH/../shared/s.sh"`); and
  `cd "$GITHUB_ACTION_PATH" && sh run.sh` places what follows the `cd` there. Each of these made the job always run
  before. A path that leaves the repository still does.
