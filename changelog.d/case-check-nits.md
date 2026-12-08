### Skipping

- A glob too big for cigen to check its letter case (over globset's size limit even on its own) is an error naming it,
  so it's never hashed unchecked. The error quotes the glob's first 80 characters and its length rather than all of it.
