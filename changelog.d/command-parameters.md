### Skipping

- A command's `<< parameters.x >>` is read with each value a call gives it, whatever the value: several words
  (`extra: ffmpeg libpam-dev`), an empty default, or shell syntax. Before, only a single plain word was put in, so a
  step such as `apt-get install -y base << parameters.extra >>` made its job always run even though every call gave
  a literal. An argument that holds a template itself (`<< pipeline.parameters.x >>`) is still a value cigen can't
  see.
- The skip reader puts a command's parameters in by calling the same single pass the GitHub provider fills them
  with, under CircleCI's rules on CircleCI. Before, it filled the text again after putting a value in, and read
  `\<<` as an escape on GitHub too, so a value that ended in a backslash, built a template, or filled
  `\<< parameters.x >>` inside quotes could hide a script the step runs: the job skipped when that script changed.
  On CircleCI, a value that builds a tag (`<` before `< parameters.x >>`) makes the job always run.
