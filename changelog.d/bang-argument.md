### Skipping

- A step with `!` as an argument (`test ! -f x`, `[ ! -d x ]`, `find . ! -name x`) lets its job skip. cigen read every
  `!` as negating a command, refused it, and the job always ran; `!` still negates where a command starts.
