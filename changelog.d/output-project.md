### Skipping

- A config generated into a folder above its project (`cigen generate --config app/.cigen --output .`, or
  `--base-dir app --output .`) hashed with the config at the output directory's root, if there was one, so a change
  to the project's inputs could leave its jobs skipped. Every generated `cigen hash`, `cigen plan` and `cigen flags`
  now names the project with `--base-dir <project>`, and the header's `# Regenerate with:` line runs from the output
  directory (#439).
