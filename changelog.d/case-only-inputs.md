### Skipping

- An input glob that matches no files, but matches some in another case (`README.MD` when git has `README.md`), is an
  error naming git's spelling, when the config loads and when the job hashes. Windows and macOS open the file in either
  case, so the job would have skipped when it changed. `cigen generate` warns about files that differ only in case where
  an input matches one. (#301)
