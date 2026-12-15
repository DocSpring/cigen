### Skipping

- The search for a script that writes `$GITHUB_PATH`, `$GITHUB_ENV` or `$BASH_ENV` no longer follows the file names in
  a Markdown file that another file names only in comments. A comment in a rake file that names a doc, which links to
  notes that mention `$BASH_ENV`, no longer refuses every `rake` step. The doc's own text is still searched. A doc
  named on any line that isn't a `#` or `//` comment, or one the step names, is followed as before.
