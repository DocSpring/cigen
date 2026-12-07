### Skipping

- A command's `<< parameters.x >>` is read with each value a call gives it, whatever the value: several words
  (`extra: ffmpeg libpam-dev`), an empty default, or shell syntax. Before, only a single plain word was put in, so a
  step such as `apt-get install -y base << parameters.extra >>` made its job always run even though every call gave
  a literal. An argument that holds a template itself (`<< pipeline.parameters.x >>`) is still a value cigen can't
  see.
