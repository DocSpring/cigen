### Skipping

- A path through a link that `git mv` moved or macOS's `ditto` copied makes the job always run, as one through a `cp`
  or `mv` copy did. A path under where `tar`, `unzip`, `ditto -x`, `7z` or `unar` extracts an archive does too,
  since the archive may hold links. Before, a write through such a link left the project and the job still skipped
  (#588).
