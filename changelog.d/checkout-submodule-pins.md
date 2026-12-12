### Skipping

- A job whose checkout sets `submodules` can skip. Its hash reads every submodule's pin, whatever its `inputs` say, so
  it runs when a commit moves one, or edits `.gitmodules`. Before, such a job ran on every commit. A step that runs
  `git submodule` under `trust_inputs` counts the pins too. `cigen explain` lists each pin as a `submodule pin`.
