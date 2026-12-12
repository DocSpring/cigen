### Skipping

- A job whose checkout sets `submodules` can skip. Its hash reads every submodule's pin, whatever its `inputs` say, so
  it runs when a commit moves one. Before, such a job ran on every commit. `cigen explain` lists each pin as a
  `submodule pin`.
