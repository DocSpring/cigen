### Skipping

- Inside a local action (`uses: ./path`), `$GITHUB_ACTION_PATH` and `${{ github.action_path }}` are read as that
  action's own directory, a nested action's included, so a job using one can skip. `run: $GITHUB_ACTION_PATH/script.sh`
  run as the command, even with no shebang, hashes the script, and an input may reach it through the step's `env:`. A
  `..` under it hashes a shell script it reaches elsewhere in the repository
  (`sh "$GITHUB_ACTION_PATH/../shared/s.sh"`), read as the action's own files are.
  `cd "$GITHUB_ACTION_PATH" && sh run.sh`, as a step's first command, places the literal words after it there. Each of
  these made the job always run before. A path that leaves the repository, a `..` to anything but a shell script, an
  expansion or `pwd` after the `cd`, a `${{ env.… }}` expression in the action, and the action path passed in `with:`
  still make it always run.
