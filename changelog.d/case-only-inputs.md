### Skipping

- An input glob that matches no files, but matches some in another case (`README.MD` when git has `README.md`) that none
  of the job's other inputs hash, is an error naming git's spelling, when the config loads and when the job hashes. A
  submodule named in another case counts too. Windows and macOS open the file in either case, so the job would have
  skipped when it changed. `['readme.md', 'README.md']` stays valid. `cigen generate` warns about files that differ only
  in case where an input matches one, and about an input that matches some files only ignoring case (`Split/**` with
  `split/two.rs`). Case is compared in ASCII only, as git does. (#301)
- An input glob that starts with `!` is an error, in `inputs`, `input_groups` and `unclaimed`. In gitignore it would
  exclude files, but in a list of inputs it matched nothing, so `['**', '!plugins/**']` silently hashed every file. Use
  `exclude` instead. (#346)
