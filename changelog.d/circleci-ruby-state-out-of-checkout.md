### CircleCI

- The ruby module on CircleCI keeps the file its gem cache's key reads (the Ruby, the OS release and Bundler's groups)
  under `/tmp/cigen/ruby`, out of the checkout, as on GitHub Actions, so a step that fails on an untracked or ignored
  file (an untracked-files check, `git status --ignored`) no longer finds `vendor/.cigen-ruby`. It's written to `/tmp`
  even when `TMPDIR` is elsewhere (a macOS executor), since that's where the key reads it. The file's contents are
  the same, so the gem cache's keys keep their values and saved gems still restore. **After upgrading, every job that
  uses the ruby module runs once,** on GitHub Actions too: a job's hash covers the steps its modules generate for each
  provider. That's the safe direction.
