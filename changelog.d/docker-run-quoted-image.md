### Skipping

- A step that builds an image and runs it, the tag holding a variable cigen can't see
  (`docker build -t "app:${SHA}" .` then `docker run "app:${SHA}"`), is now read: the run counts as the build's
  ([#933](https://github.com/DocSpring/cigen/issues/933)). Before, a trusted step stopped being read there, and the
  build's `.` made the job hash every file. A variable set again between the build and the run is still refused.
