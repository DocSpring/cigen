### Skipping

- In a sparse checkout, a symbolic link the checkout left out is hashed from git as it is in a full checkout: its
  text, where it leads (through other left-out links) and what it reaches. A job with such a link among its inputs can
  skip there now; only a link git can't give (a blob it can't fetch) makes the hash a value used once.
