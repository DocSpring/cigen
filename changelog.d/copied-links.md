### Skipping

- A copy, move or hard link of a symbolic link is a link too (#580). `cp -P`, `cp -a`, `mv`, `rsync -a` or `ln` of a
  link the checkout has (`tools/up -> ../..`), or a copy of a folder holding a link, the checkout's or the job's, then
  a later step writing through the copy (`echo hi > up4/x.log`), wrote outside the project while the job skipped.
  Such a path now makes the job always run. A source under a link or a submodule, or one holding a submodule, counts
  as holding links. A link the job makes is matched in any case, as a macOS or Windows disk reads it.
