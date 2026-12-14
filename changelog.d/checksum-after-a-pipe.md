### Skipping

- A checksum tool after a pipe is read: `cat db/schema.sql | shasum` and `sha256sum` and its kin with no argument (or
  `shasum -a 256`) print a digest of what the pipe carries and open nothing. With `-c`, a file or any other flag the
  step is still refused, since the tool may open files cigen doesn't hash.
