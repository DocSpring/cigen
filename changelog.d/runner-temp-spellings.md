### Skipping

- A cache or an artifact restored into the runner's temporary directory is recognised in macOS's, Windows' and
  container jobs' spellings too (`/Users/runner/work/_temp`, `D:\a\_temp` on any drive, `/__w/_temp`), as well as Linux's
  ([#916](https://github.com/DocSpring/cigen/issues/916)). A later step that reads from it makes the job run every
  time, as it does on Linux.
