### Skipping

- A glob through a link to a directory counts the link's text as well as the files it matches there (#539). Adding a
  link, or pointing one elsewhere, onto files the glob already matched by their own paths now reruns the job; before,
  the job skipped though it saw new files through the link. A link out of the repository counts by its text when the
  glob starts with its name (`ext/**`), and `cigen explain` lists each counted link.
- A glob through a loop of links to directories matches the files it reaches round the loop, up to 16 links deep, and
  no longer lists the links in it, which made every job that globbed through such a loop rerun when the loop changed.
- The warning for an exclude that removes nothing adds that excludes match each file by its own path, not through a
  link.
