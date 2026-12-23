### Skipping

- A script a step runs or sources may now write `$GITHUB_ENV`, `$GITHUB_PATH` or `$BASH_ENV` when each line that
  mentions one is a line the step could write itself, as in `echo "S3_DIR=$HOME/s3" >> "$GITHUB_ENV"` (#586). Later
  steps are then read instead of refused. Any file the script leads to is still searched as before.
- A guard, `if [ -n "${GITHUB_ENV:-}" ]; then`, and a brace group of such lines with one redirect,
  `{ echo A=1; echo B=2; } >> "$GITHUB_ENV"`, now read in a step and in such a script.
