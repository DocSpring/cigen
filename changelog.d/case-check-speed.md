### Skipping

- The input case check (#301) is fast again on large repositories: each pattern is matched once, in one pass over the
  files for every pattern, the case-ignoring match runs only where it's needed, and `cigen generate` lists the files
  once. On 50,000 files and 100 globs, `cigen validate` takes 0.1 s instead of 0.7 s, and `cigen generate` 0.6 s instead
  of 2 s.
- `cigen validate` and `cigen generate` agree with `cigen hash` on what a job hashes when one of its globs has an
  escape (`d/\[k\].md`). Outside git, the case error sees ignored files too, since hashing reads them. Every refused glob
  of a job is named, as a problem of its own (once, however often the job lists it), a pair of files that differ only
  in case gets one warning, and `\!x.md` gets an error saying to write `/!x.md` (`docs/\!n.md` to write `docs/!n.md`,
  and `[\!a]` to move the `!` later in the class).
