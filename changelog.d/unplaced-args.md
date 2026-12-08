### Skipping

- A number no longer makes a job always run (#430): the processor count (`$(nproc)`) and arithmetic on it and literal
  numbers, as an option's value (`bundle install --jobs $(($(nproc) - 1))`, `make -j$(nproc)`) or in a `$GITHUB_ENV`
  line (`echo "N=$(($(nproc) / 2))" >> "$GITHUB_ENV"`), and `compgen -G` with a glob. Arithmetic on a variable, a bare
  number and `compgen -C`, `-F` and `-W` still do.
- `validate`'s `job_never_skips` warning and `explain` say why such a job always runs as `generate` does, quoting the
  step and the word, in place of "a directory cigen can't place".
