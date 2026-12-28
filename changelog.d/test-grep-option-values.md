### Skipping

- A single-quoted `grep` pattern after a long option given its value as the next word, as in
  `grep -r --include '*.sh' 'x$' .`, is now read as the pattern. cigen used to take the option's value for the
  pattern, and refused the step.
