### Skipping

- Steps from a Rails CI that made every job always run, though none decides which project files run, are read
  (#431):
  - A command substitution's commands are read as the step's own, so a value cigen can't see inside one stands where
    it would stand in the step (`name=$(basename "$(dirname "$dir")")`,
    `MODEL_DIR="$(echo "$dirs" | tr '\n' ',')" bin/rake annotate:clean`); `X=$(sh $S)` still makes the job run.
    `basename` and `dirname` join the commands that run nothing.
  - An inline `sed`, `awk` or one-line print that cigen proves only filters may follow a pipe
    (`getent hosts db | awk 'NR == 1 { print $1 }'`), and its `$` and glob characters are its own text.
  - A subshell after `!` is read when nothing in it changes directory (`if ! (bin/rails runner x); then …`).
  - `ruby -e` may print a constant or its predicate in a string (`"#{RubyVM::YJIT.enabled?}"`) after a
    `--disable=…` option.
  - On GitHub, an expression whose value is a plain token (`github.run_id`, `run_number`, `run_attempt`, `sha`,
    `job` and `event_name`, `job.check_run_id`, `runner.os`, `runner.arch`) is read as a variable, and may name the
    file a copy or a redirection writes in the project (`cp tmp/report.json tmp/report-${{ job.check_run_id }}.json`);
    no later command of the step may run what was written there.
