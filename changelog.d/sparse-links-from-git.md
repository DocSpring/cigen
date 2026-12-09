### Skipping

- In a sparse checkout, a symbolic link the checkout left out is hashed from git as it is in a full checkout: its
  text, where it leads (through other left-out links) and what it reaches. A job with such a link among its inputs can
  skip there now; only a link git can't give (a blob it can't fetch) makes the hash a value used once.
- A symbolic link's target file hashes as an input file does, by its git blob and the attributes that decide its
  checkout bytes, so a `.gitattributes` change to it (`eol`, a filter) moves the hash, in a full checkout or a sparse
  one. Jobs that read links hash differently than in the last release, so each runs once after upgrading.
