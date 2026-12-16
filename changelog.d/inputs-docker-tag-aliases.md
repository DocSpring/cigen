### Skipping

- A container started from a name that `docker tag` gave an image is hashed by the image the tag names (#831). Before,
  cigen looked the name up in its registry. That failed and ran the job every time, or found an unrelated image, so a
  job could skip when the image it really ran had moved. A tag that may not have run first adds its source beside the
  name.
