### CircleCI

- The continued config (`main.yml`) declares cigen's own pipeline parameters, `skip_cache` and the placements'
  `force_default` parameter, so a job there can read the value the pipeline was started with. A job that starts the
  pipeline again can then pass `skip_cache` on. A project parameter with the same name is now refused. Before, its definition
  replaced cigen's without a word (#879).
