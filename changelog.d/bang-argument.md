### Skipping

- A step with `!` as an argument (`test ! -f x`, `[ ! -d x ]`, `find . ! -name x`) lets its job skip. cigen read every
  `!` as negating a command, refused it, and the job always ran; `!` still negates where a command starts.
  A `!` after `time` and its options (`time -p ! cmd`) negates the command after it, as bash reads it, and that
  command is checked like any other.
