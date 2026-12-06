### Skipping

- The lines that add cigen's state to `.git/info/exclude` are shorter (387 bytes, from 603), so a job that carries
  them inline grows less, and an entry already on a line ending in CRLF counts, so a rerun no longer adds it again.
