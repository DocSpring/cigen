### Skipping

- A job's hash covers the files its Rust sources compile in with `include_str!`, `include_bytes!` or `include!` from
  outside what the job already hashes (#554): a literal path from the source's directory, or
  `concat!(env!("CARGO_MANIFEST_DIR"), "/…")` from the crate's, and in a `.rs` file compiled in with `include!`, from
  its own directory. Before, a job whose inputs were the crate's folder
  skipped when only such a file changed, and an `inputs` list naming them went stale as code started or stopped
  including one. One that leaves the project makes the job always run. `cigen explain` names each as "compiled in by"
  its source. A job whose sources compile in such a file hashes differently once after upgrading.
