### Skipping

- A regex in a Ruby input that matches load calls (`/require_relative\s+['"]/`) no longer reads as a
  `require_relative` cigen can't work out. Before, every job that hashed the file never skipped. A call cigen can't
  read, such as one continued onto the next line with a backslash, still makes its job run.
