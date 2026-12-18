### Skipping

- A step that checks files it doesn't name is refused, so editing one of them can no longer leave its job skipping
  (#637). That covers `sha3sum -c`, `b3sum -c`, `xxhsum -c` and any `rhash` check. It also covers a signature check
  that names only the signature: `gpg --verify file.asc`, `gpg --verify-files`, `gpgv file.asc` and a bare
  `gpg file.asc`. Name the data file as well (`gpg --verify file.asc file`), and cigen hashes both.
