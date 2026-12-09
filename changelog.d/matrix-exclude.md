### Config

- A cigen `matrix:` takes `exclude` (#457): each entry drops every combination whose keys all have the values it gives,
  as GitHub's `strategy.matrix.exclude` does (by each value's text, exactly), so a test matrix minus one store on a newer database version is one job
  rather than two. The other combinations keep their names and hashes. An entry naming a key or value the matrix
  doesn't have, an empty entry, and an `exclude` that leaves nothing are errors. `include` isn't supported, and says
  so: list the entries instead. A matrix key whose value isn't a list now names the key, rather than "data did not
  match any variant of untagged enum JobMatrix". `exclude` and `include` are now reserved: neither can be a matrix
  key.
