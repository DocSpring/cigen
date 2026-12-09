### Skipping

- A number no longer makes a job always run (#430): the processor count (`$(nproc)`) and arithmetic on it and literal
  numbers, as the value of an option that takes a count (`bundle install --jobs $(($(nproc) - 1))`, `make -j$(nproc)`;
  `-n` and `-P` only for `xargs`, `pytest` and the parallel_tests commands) or in a `$GITHUB_ENV` line
  (`echo "N=$(($(nproc) / 2))" >> "$GITHUB_ENV"`). After any other option (`python -u $((2+2))`, `make -f $(nproc)`),
  arithmetic on a variable and a bare number still do.
- `compgen -G 'tmp/*.json'` with the glob quoted and inside the project no longer makes a job always run, and the glob
  is an input, inside a command substitution too, so adding or removing a tracked file it matches reruns the job. Any
  other compgen still does.
- `validate`'s `job_never_skips` warning and `explain` say why such a job always runs as `generate` does, quoting the
  step and the word, in place of "a directory cigen can't place".
