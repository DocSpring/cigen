### Skipping

- A checksum check of a checklist file makes the job always run (#620): `sha256sum -c vendor/SHA256SUMS`,
  `sha256sum -c < vendor/SHA256SUMS` and `{ sha256sum -c; } < vendor/SHA256SUMS` (and `shasum`, `md5sum`, the other
  `*sum` tools and `cksum`, through `sudo` or `!` or not, and a long option's prefix such as `--ch`) read the files the
  checklist names, which cigen doesn't hash, so a change to one left the job skipping.
