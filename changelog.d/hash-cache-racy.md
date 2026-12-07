### Skipping

- `cigen hash --cache` no longer reuses a file's digest when the file changed within the same second at the same size,
  as checking out another commit could (#394, a false skip). An entry now compares nanosecond modification time,
  change time and inode, and a file changed within a second of the run is never kept, so a change in the same tick
  as the hash can't hide behind an unchanged signature.
  The cache is written atomically and carries a format version: one that can't be read, from an older cigen or of
  another version is ignored (every file is hashed again) rather than failing the hash.
