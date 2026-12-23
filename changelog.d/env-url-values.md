### Skipping

- A `$GITHUB_ENV` line may now hand later steps a URL built from a computed value, when the value is trimmed to safe
  characters (#586). One example is `echo "S3=http://127.0.0.1:${port%%[!0-9]*}" >> "$GITHUB_ENV"`. A plain `$port`
  is still refused, because it could hold a line break that sets any variable for later steps. The URL must start
  with a literal `http://` or `https://`, and the class may hold only `0-9`, `A-Z`, `a-z`, `.`, `_`, `:` and a final
  `-`.
