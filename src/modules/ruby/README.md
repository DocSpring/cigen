# `ruby` module

Installs Ruby at the version your project pins, runs a frozen `bundle install`, and caches the installed gems.

```yaml
jobs:
  test:
    modules: [ruby]
    inputs: ['app/**', 'lib/**', 'spec/**']
    steps:
      - run: bundle exec rspec
```

## Parameters

| Parameter | Default                                                                             | Meaning                                                                                                      |
| --------- | ----------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------ |
| `version` | what `.ruby-version` or `.tool-versions` in `path` or the root says, else an error | a Ruby version (`3.4.1`, `3.4`, `jruby-9.4`), or `preinstalled` for the Ruby the image or runner already has |
| `install` | `true`                                                                              | run `bundle install` with the lockfile frozen                                                                |
| `cache`   | `true`                                                                              | cache the installed gems                                                                                     |
| `without` | `[]`                                                                                | Bundler groups to leave out (`BUNDLE_WITHOUT`), such as `[development]`                                      |
| `path`    | `.`                                                                                 | the directory holding the `Gemfile`                                                                          |

- The version file is `.ruby-version` (its first line), or the `ruby` line of `.tool-versions`, in `path`, else at the
  root. Both in one directory, or a file and `version:`, are an error. `version: preinstalled` ignores them.
- A version without a patch (`3.4`) or an engine alone (`jruby`) is fine: it resolves the same way on every run. On
  GitHub Actions, `ruby/setup-ruby` picks the newest matching release from the version list in the commit the module
  pins, so the result changes only when the module moves to a newer commit, which changes the job's hash. On CircleCI
  the job's image decides, and the image is part of the job's hash.
- A nightly build (`head`, `ruby-head`, `jruby-head`, `debug`, `asan` and the rest of what setup-ruby builds every day)
  is an error: it changes under the same name, so cigen would skip a job that fails on today's build. Run nightly Ruby
  in a job without the module.
- The `Gemfile` may be `gems.rb` (with `gems.locked`); both in one directory is an error, as in Bundler. A frozen install
  and the cache need the lockfile; without one, set `install: false` and `cache: false`. The cache needs the install.
- Bundler is the version the lockfile's `BUNDLED WITH` names: setup-ruby installs it on GitHub, and Bundler switches to
  it by itself on CircleCI.

## What it adds to a job

**GitHub Actions**:

1. With `without`, a step that writes `BUNDLE_WITHOUT` (the groups, joined with `:`) to `$GITHUB_ENV`, so the install,
   the cache key and every later `bundle exec` agree.
2. `ruby/setup-ruby`, pinned to a commit, with `ruby-version` set to the pinned version, `working-directory: <path>`
   when `path` isn't `.`, and `bundler-cache: true` with the cache. setup-ruby then runs the install with the lockfile
   frozen (Bundler's `deployment` setting) and caches the gems, keyed by the Ruby, the groups and the lockfile.
   `version: preinstalled` adds no setup step, and with the cache it's an error: the cache comes from setup-ruby.
3. Without the cache, the install: `BUNDLE_FROZEN=true bundle install`, after `cd <path> &&` when `path` isn't `.`.

**CircleCI**: Ruby comes from the job's image. With a pinned version, the image must be `ruby` or `cimg/ruby` with a tag
that starts with that version (`cimg/ruby:3.4.1` for `3.4`), or generation fails and says what to change; any other
image, or a version that isn't a number (`jruby-9.4`), needs `version: preinstalled`. Then:

1. A step that sets `BUNDLE_PATH` to `<path>/vendor/bundle`, `BUNDLE_FROZEN=true` and `BUNDLE_WITHOUT` in `$BASH_ENV`,
   so later steps' `bundle exec` find the gems, and records the Ruby the image runs (engine, version and platform).
2. `restore_cache`, keyed by `{{ arch }}`, that Ruby and the lockfile, falling back to the newest cache for the same
   Ruby. A cache from another Ruby is never restored, so native extensions built for one Ruby never load in another.
3. `bundle install`, after `cd <path> &&` when `path` isn't `.`.
4. After the job's steps, `save_cache` of `<path>/vendor/bundle`.

## Inputs

The module adds `Gemfile`, `Gemfile.lock`, `gems.rb`, `gems.locked`, `*.gemspec`, `.bundle/config`, `.ruby-version` and
`.tool-versions` in `path` and in each folder above it (Bundler walks up to find its Gemfile and config). The installed
gems are never an input. Its resolved parameters and its steps for every provider go into the job's hash, so a version
change, a new setup-ruby commit or a change to `without` reruns the job.

Not covered: files a Gemfile loads with `eval_gemfile`, and the code of gems it names with `path:` outside `path`.
Declare those in the job's `inputs`.
