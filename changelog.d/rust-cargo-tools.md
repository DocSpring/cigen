### GitHub Actions

- The `rust` module installs cargo tools on GitHub Actions with `tools:` (`tools: [cargo-hack, cargo-deny@0.18]`),
  through `taiki-e/install-action` pinned to a commit (#804). A tool with an exact version installs that version. A
  tool with no version, or a line such as `0.18`, installs the newest stable release it takes in. Each tool's
  release is in the job's hash, so a new release or a changed pin reruns the job.
