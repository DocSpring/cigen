### Skipping

- A variable a step set to plain text earlier is read as that text where the step uses it later. After `FLAGS=""` on
  its own line, `rspec $FLAGS spec/models` is no longer refused as a value cigen can't see. The assignment must stand
  alone at the top level, outside any `if`, loop, group or function, and nothing else in the step may change it.
