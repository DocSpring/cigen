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

| Parameter     | Default                                                                                               | Meaning                                                                                                                                                                                          |
| ------------- | ----------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `version`     | what `.ruby-version` or `.tool-versions` in `path` or the nearest folder above it says, else an error | a Ruby version (`3.4.1`, `3.4`, `jruby-9.4`), or `preinstalled` for the Ruby the image or runner already has; version files beside it must name the same version                                 |
| `install`     | `true`                                                                                                | run `bundle install` with the lockfile frozen                                                                                                                                                    |
| `cache`       | `true`                                                                                                | cache the installed gems                                                                                                                                                                         |
| `without`     | `[]`                                                                                                  | Bundler groups to leave out (`BUNDLE_WITHOUT`), such as `[development]`                                                                                                                          |
| `with`        | `[]`                                                                                                  | optional Bundler groups to install too (`BUNDLE_WITH`), such as `[pam_authentication]`                                                                                                           |
| `only`        | `[]`                                                                                                  | install only these Bundler groups (`BUNDLE_ONLY`), such as `[default, test]`; not with `with` or `without`                                                                                       |
| `path`        | `.`                                                                                                   | the directory holding the `Gemfile`                                                                                                                                                              |
| `save_branch` | the repository's default branch on GitHub, `main` on CircleCI                                         | on GitHub, the only branch that saves the gem cache, which other branches restore; on CircleCI, the only branch whose saved gems other branches restore. `"*"`: every branch saves (GitHub only) |

- The version file is `.ruby-version` (its first line), or the `ruby` line of `.tool-versions`, in `path`, else in the
  nearest folder above it, up to the root. Both in one directory are fine when they name the same Ruby (a `ruby-`
  prefix aside): setup-ruby reads `.ruby-version`, and both are hashed. When they disagree, it's an error naming both
  files and versions and the `ruby` line to change.
- `version:` beside version files is fine when they all name the same version, trimmed and with a `ruby-` prefix aside
  (`4.0` doesn't match `4.0.10`): setup-ruby gets `version:`'s value, as without files, and every file is hashed. A
  mismatch is an error naming `version:`'s value and each file's. `version: preinstalled` ignores the files. `system`
  is an error: it's whatever Ruby the machine has.
- A nightly build (`head`, `ruby-head`, `jruby-head`, `debug`, `asan` and the rest of what setup-ruby builds every day)
  is an error: it changes under the same name, so cigen would skip a job that fails on today's build. Run nightly Ruby
  in a job without the module.
- The `Gemfile` may be `gems.rb` (with `gems.locked`); both in one directory is an error, as in Bundler. A frozen install
  and the cache need the lockfile; without one, set `install: false` and `cache: false`. The cache needs the install.
- `without`, `with` and `only` set `BUNDLE_WITHOUT`, `BUNDLE_WITH` and `BUNDLE_ONLY` (each group list joined with `:`)
  for the install and every later step. Each group may hold only letters, digits and `._+-`. `only` names
  every group to install, so it can't be combined with `with` or `without`.
- Bundler is the version the lockfile's `BUNDLED WITH` names: setup-ruby installs it on GitHub, and Bundler switches to
  it by itself on CircleCI.

## What it adds to a job

Gems go to `<path>/vendor/bundle`. The cache's key names the Ruby that runs (engine, version and platform), the OS
release, the Bundler groups and the lockfile, so gems with native extensions never load in another Ruby or OS, and
gems installed for one set of groups never restore into a job that installs another. The groups in the key are the
module's `without`, `with` and `only`, and for any it leaves empty, the `BUNDLE_WITHOUT`, `BUNDLE_WITH` or
`BUNDLE_ONLY` the job sets itself (in its `env:`), read when the job runs. The key also has Bundler's local config
(`<path>/.bundle/config`, or the folder `BUNDLE_APP_CONFIG` names), whose group settings come before the environment's,
so a committed `.bundle/config` that sets `BUNDLE_WITHOUT` changes the key as well as the job's hash.
The gems are saved right after the install, before the job's own steps run, and `bundle clean` first removes gems the
lockfile no longer names.

**GitHub Actions**:

1. With a pinned version, `ruby/setup-ruby`, pinned to a commit, with `working-directory: <path>` when `path` isn't `.`.
   When the version comes from a file in `path`, setup-ruby reads that file itself, so the job installs what the file
   says even before the workflow is regenerated (`cigen hash` warns that the workflow is stale until it is); otherwise
   `ruby-version` is set to the version. A version without a patch (`3.4`)
   or an engine alone (`jruby`) resolves from the version list in the commit the module pins, so the Ruby changes only
   when the module moves to a newer commit, which changes the job's hash. That holds on GitHub-hosted runners, which
   setup-ruby has builds for. `version: preinstalled` adds no setup step.
2. A step that sets `BUNDLE_PATH`, `BUNDLE_FROZEN=true` and the group settings in `$GITHUB_ENV`, so the install, the
   cache key and every later `bundle exec` agree, and records the Ruby, the OS release and a checksum of the groups and
   Bundler's local config for the key.
3. `actions/cache/restore`, falling back to the newest cache for the same Ruby, OS and groups.
4. `bundle install`, after `cd <path> &&` when `path` isn't `.`.
5. `actions/cache/save`, when the restore missed, only on a `push`, `workflow_dispatch` or `schedule` run of
   `save_branch` (unset, the repository's default branch), or the `closed` run of a pull request merged into it. Open
   pull requests, merge groups and other branches restore `save_branch`'s gems and save nothing, so they don't evict
   them from the repository's 10 GB cache; `save_branch: "*"` (quoted) lets every branch save, pull requests and merge
   groups included. `pull_request_target`, `issue_comment` and `workflow_run` run in the default branch's cache scope
   but can build a pull request's code, and Bundler trusts the gems it finds installed. setup-ruby's own `bundler-cache`
   saves on every ref and under those triggers, and has no input to stop it, so the module doesn't use it.

**CircleCI**: Ruby comes from the job's image. With a pinned version, the image must be `ruby` or `cimg/ruby` with a tag
that names an exact Ruby within the pin (`cimg/ruby:3.4.1` or `cimg/ruby:3.4.1-browsers` for `3.4`), or generation fails
and names the tag to use. A tag like `3.4` moves to each new patch release under the same text, and only the text is
hashed, so cigen would skip the job on a Ruby it never ran on; an image pinned by digest (`@sha256:…`) can't move, so its
tag only has to match the pin. Any other image, or a version that isn't a number (`jruby-9.4`), needs
`version: preinstalled`. With `preinstalled`, cigen doesn't hash the Ruby itself, only the image's name, so pin the image
by an exact tag or a digest: on a moving tag (`cimg/ruby:3.4`, `latest`), a new Ruby would skip on an older Ruby's pass.
Then:

1. A step that sets `BUNDLE_PATH`, `BUNDLE_FROZEN=true` and the group settings in `$BASH_ENV`, so later steps'
   `bundle exec` find the gems, and records the Ruby the image runs, its OS release and the groups in
   `/tmp/cigen/ruby[/<path>]/ruby-key`, out of the checkout.
2. `restore_cache`, keyed by `{{ arch }}`, that file, the branch and the lockfile. It tries the job's own
   branch, then `save_branch`'s save for the same lockfile, then `save_branch`'s newest. CircleCI's cache is shared by
   every branch, so each branch saves under its own name and `save_branch` never restores another branch's gems.
   CircleCI has no value for the default branch, so unset, `save_branch` is `main` there: in a repository whose
   default branch is another, set it, or each branch restores only its own gems.
3. `bundle install`, after `cd <path> &&` when `path` isn't `.`.
4. `save_cache` of `<path>/vendor/bundle`.

## Inputs

The module adds `Gemfile`, `Gemfile.lock`, `gems.rb`, `gems.locked`, `*.gemspec`, `.bundle/config`, `.ruby-version` and
`.tool-versions` in `path` and in each folder above it (Bundler walks up to find its Gemfile and config), and the
gemspecs of the path gems the lockfile names (`gem 'billing', path: 'engines'`), found as Bundler finds them: with the
source's `glob:`, else `{,*,*/*}.gemspec`, so a gem one folder down counts. A path gem outside the
repository is an error. The installed gems are never an input. Its resolved parameters and its steps for every provider go into the job's hash, so a version
change, a new setup-ruby commit or a change to `without`, `with` or `only` reruns the job. A change to the job's own
`env:` is in its hash too.

A frozen install or the cache needs the lockfile, so without one the module refuses them. With `install: false` and
`cache: false` and no `Gemfile.lock` (or `gems.locked`) beside the Gemfile, a `bundle install` the job runs itself picks
the gems' versions then, and a new release of one changes nothing cigen hashes: a job that passed keeps skipping.
`cigen validate` notes each such `path` (code `lockfile_missing`), and `cigen explain` notes it beside the lockfile's
line. Commit the lockfile, or rely on a scheduled run (`triggers: schedules`), which runs every
job. The note changes no hash.

Not covered: files a Gemfile loads with `eval_gemfile`, and the code of path gems (only their gemspecs are inputs).
Declare those in the job's `inputs`.
