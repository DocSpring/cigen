### Skipping

- The warning a step gets for running after one that may write `$GITHUB_PATH`, `$GITHUB_ENV` or `$BASH_ENV` now
  names a file that writes it (`one such file is tools/w.sh`), the script that does the write rather than the one the
  step names (#658).
