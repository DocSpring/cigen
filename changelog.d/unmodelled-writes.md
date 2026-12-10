### Skipping

- A path that `touch`, `chmod`, `rm`, `chown` or any other program names outside the project makes the job always
  run (#564). `cd a/b && touch ../../../y` made a file outside the checkout, and `chmod +x ~/.local/bin/x` changed a
  file a later step may run, while the job skipped. Programs that only read, print or test what they name (`cat`,
  `ls`, `grep`, `test`), a plain `mkdir -p` (its folders are empty), and paths under `/tmp` or `$RUNNER_TEMP` are
  unaffected.
