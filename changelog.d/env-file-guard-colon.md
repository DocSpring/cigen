### Skipping

- A script a step runs may check that `$GITHUB_ENV`, `$GITHUB_PATH` or `$BASH_ENV` is set with
  `: "${GITHUB_ENV:?}"` and still read as the step's own writes, like the `if [ -n "${GITHUB_ENV:-}" ]` guard. The
  check may carry a literal message. One whose message holds a `$`, a backtick, a quote or a backslash may run a
  command, so the script is searched as before.
