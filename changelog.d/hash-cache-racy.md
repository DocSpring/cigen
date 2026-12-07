### Skipping

- `cigen hash --cache` no longer reuses a file's digest when the file changed within the same second at the same size,
  as checking out another commit could (#394, a false skip). An entry now compares nanosecond modification time,
  change time and inode. A file not older than the cache file itself is hashed again, as git does for its index.
  The cache is written atomically and carries a format version: one that can't be read, from an older cigen or of
  another version is ignored (every file is hashed again) rather than failing the hash.
