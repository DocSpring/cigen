### Commands

- `cigen-store-conformance` (in `crates/passstore-conformance`, built from source) checks a pass store against cigen's
  HTTP protocol from outside, so another store can be held to the reference store's behaviour. It runs the protocol's
  cases over HTTP with a command you give it that mints tokens and one that registers repositories. Its tokens carry a
  40-hex `sha`, as GitHub's ID tokens do.
