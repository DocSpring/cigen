### Skipping

- More downloaders are writes (#634). A copy from cloud storage into the project (`aws s3 cp`/`sync`, `gsutil cp`,
  `gcloud storage cp`, `rclone copy`/`copyto`/`sync`, `azcopy copy`, `az storage blob download`) and `axel -o` count
  as a download, so a later step that runs what they fetched makes the job always run; an upload doesn't. Outside the
  project, these, `aria2c -d`/`-o` and HTTPie's `--download -o` make the job always run, as `curl -o` does.
- Any other program given a URL and an output option (`-o`, `-O`, `-d`, `--output`, `--dir`, `--dest` and the like) or
  a destination after the URL (`helm pull URL -d charts`, `npx degit https://github.com/o/r ci`) makes the job always
  run, since cigen can't tell where it writes. These skipped before.
