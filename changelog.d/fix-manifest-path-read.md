### Skipping

- A manifest given to `cargo` or `cross` as `--manifest-path` is read as data (#1088). cigen used to follow the
  files its text mentions as scripts. One mention could lead to a Markdown guide with a shell snippet, and then every
  later step was refused. The manifest is still an input, so editing it reruns the job.
