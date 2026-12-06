### Config

- A relative LTS version (`lts/-1`) is still refused, now with a message that names the line to write instead
  (`lts/iron`, or its major version).

### Docs

- The `node` module's docs say how a cigen `matrix:` job gives each instance its own Node, with
  `version: '${{ matrix.node }}'` resolved per instance, and that a GitHub `strategy` matrix value is refused.
