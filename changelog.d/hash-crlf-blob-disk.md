### Skipping

- A file committed with CRLF line endings, hashed from the disk under `core.autocrlf` (outside CI, or where the checkout
  check failed), no longer hashes as the LF version another commit stores. `git hash-object` converts without reading
  the index, so a file `git diff` finds unchanged now takes the index's object ID (#736).

### Upgrading

- Entries in a `cigen hash --cache` file are keyed on each file's index entry now, so each file is hashed once more
  after the upgrade.
