### Skipping

- An `awk` program that writes a file from its own text (`print > "/usr/local/bin/x"`, `>>`) now makes the job run
  every time ([#610](https://github.com/DocSpring/cigen/issues/610)). Before, cigen let it stand, so a later step could
  run what it wrote and still skip. A `>` that compares (`NR > 1`, `if ($1 > 2)`) is read as before.
