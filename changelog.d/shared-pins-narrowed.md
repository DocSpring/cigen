### Skipping

- A job that lists `toolchains` no longer hashes the pins of other families' toolchains in `mise.toml`, `.mise.toml`
  and `.tool-versions` (#555): a Rust job no longer reruns when `mise.toml` pins a newer Node, in any spelling
  (`nodejs`, `asdf:…/asdf-nodejs`). Every other pin (a package, any other tool) and every other part of a mise file
  still counts, and a job whose steps run `mise` keeps every pin. A job without `toolchains` hashes the whole of each
  file, as before; a narrowed job whose project has one of these files hashes differently once after upgrading.
