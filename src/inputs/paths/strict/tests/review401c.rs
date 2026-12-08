//! Round 3 of the review of #401: rsync's remote shell with quotes, npm's options abbreviated and
//! from the environment, `npm config set`, apt's options in any case, gh's shell aliases, git's
//! `ext::` transport and apt's `Proxy-Auto-Detect`.

use super::{moves, refused};

fn refuses(texts: &[&str]) {
    for text in texts {
        assert!(
            refused(text).is_some(),
            "{text} was read: {:?}",
            moves(text)
        );
    }
}

fn reads(texts: &[&str]) {
    for text in texts {
        assert_eq!(refused(text), None, "{text}: {:?}", moves(text));
    }
}

#[test]
fn rsync_refuses_a_quoted_remote_shell() {
    refuses(&[
        "rsync -a -e \"ssh -o BatchMode=yes h '-oProxyCommand=node tools'\" src/ h2:dst",
        "rsync -a -e 'ssh \"a b\" -oProxyCommand=x' src/ h:dst",
        "rsync -a -e 'ssh h\\ -oProxyCommand=x' src/ h:dst",
    ]);
    reads(&["rsync -az -e 'ssh -p 2222' a/ h:b/"]);
}

#[test]
fn npm_options_are_matched_as_npm_abbreviates_them() {
    refuses(&[
        "npm --node-opt='--require ./tools' test",
        "npm --script-sh=./tools/s test",
        "npm --userconfig=./tools/npmrc test",
        "npm --globalconfig ./tools/npmrc ci",
        "npm_config_node_options='--require ./tools' npm test",
        "NPM_CONFIG_SCRIPT_SHELL=./tools/s npm test",
        "npm config set node-options='--require ./tools'\nnpm test",
        "npm set script-shell ./tools/s",
        "pnpm config set node-options x",
        "npm config edit",
    ]);
}

/// npm reads a command as its exact name, an alias (`c`) or a unique prefix of a name (`conf`),
/// and an option's value can stand before the command (`--loglevel warn`).
#[test]
fn npm_config_is_matched_as_npm_resolves_commands() {
    refuses(&[
        "npm conf set node-options='--require ./tools'\nnpm test",
        "npm co set node-options=x",
        "npm confi set node-options=x",
        "npm c set script-shell ./tools/s",
        "npm conf edit",
        "npm conf rm node-options",
        "npm config del node-options",
        "npm --loglevel warn config set node-options=x",
        "npm --loglevel warn set node-options=x",
    ]);
    reads(&[
        "npm conf get registry",
        "npm conf set registry https://registry.npmjs.org/",
        "npm conf list",
        "npm s config",
        "npm install config",
        "yarn conf set x",
    ]);
    reads(&[
        "npm ci --no-audit",
        "npm --prefix web ci",
        "npm_config_registry=https://registry.example.com npm ci",
        "NPM_CONFIG_LOGLEVEL=warn npm ci",
        "echo \"npm_config_store_dir=${RUNNER_TEMP}/pnpm-home/store\" >> \"$GITHUB_ENV\"",
        "npm config set registry https://registry.npmjs.org/",
        "npm config set //registry.npmjs.org/:_authToken abc",
        "pnpm config set store-dir /tmp/store",
        "yarn set version stable",
    ]);
}

#[test]
fn apt_gh_and_git_routes() {
    refuses(&[
        "apt-get --Option 'APT::Update::Post-Invoke::=node tools' update",
        "apt-get --OPTION=APT::Update::Post-Invoke::=x update",
        "apt-get --Config-File=tools/apt.conf update",
        "apt-get -o Acquire::http::Proxy-Auto-Detect=./tools/proxy update",
        "gh alias set ci '!node tools'",
        "gh alias import tools/aliases.yml",
        "GIT_ALLOW_PROTOCOL=ext git ls-remote origin",
        "git ls-remote 'ext::sh -c x' HEAD",
        "git clone 'ext::sh -c x' d",
    ]);
    reads(&[
        "apt-get -o Acquire::Retries=3 install -y curl",
        "gh alias set co 'pr checkout'",
        "gh pr view 1",
        "git ls-remote --tags origin",
    ]);
}
