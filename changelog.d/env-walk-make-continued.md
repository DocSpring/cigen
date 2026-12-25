### Skipping

- The search for writes to `$GITHUB_ENV`, `$GITHUB_PATH` or `$BASH_ENV` reads lines joined by a trailing backslash as
  one line, as the shell does. A makefile recipe such as `pytest \` followed by `$(find tests -name migrations) \` no
  longer reads as running a computed command, so cigen no longer refuses the job for it. A backslash at the end of a
  comment, or an even run of backslashes, still ends the line.
- A `CODEOWNERS` file at the project root, in `.github/` or in `docs/` is data. When another file only mentions it,
  the names it holds aren't followed.
