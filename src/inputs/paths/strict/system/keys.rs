//! The keys a step may set in a system file it writes ([`super`]). Every key here must be one
//! whose value can't name a program, a script or a path: nothing set through it can make apt or
//! dockerd run a file from the checkout. A key that takes a list of commands (`DPkg::Post-Invoke`,
//! `APT::Update::Pre-Invoke`), a program (`Dir::Bin::dpkg`), options passed to one
//! (`Dpkg::Options`) or a path (`Dir::Etc`, daemon.json's `runtimes` or `data-root`) never goes
//! here: a relative name has no `/` (`sh x.sh` runs `x.sh` from the current directory).

/// What a key's value may be.
#[derive(Clone, Copy)]
pub(super) enum Value {
    /// Digits
    Number,
    /// `true`, `false`, `yes`, `no`, `1` or `0`
    Bool,
    /// A plain word: letters, digits, `-` and `_` (`none`, `host`, `json-file`)
    Word,
    /// An `http` or `https` URL whose host is a name, not a loopback or private address
    /// ([`super::url`])
    Url,
}

/// apt.conf keys, matched without case as apt matches them.
pub(super) const APT: &[(&str, Value)] = &[
    ("Acquire::Retries", Value::Number),
    ("APT::Acquire::Retries", Value::Number),
    ("Acquire::http::Timeout", Value::Number),
    ("Acquire::https::Timeout", Value::Number),
    ("Acquire::Languages", Value::Word),
    ("Acquire::Queue-Mode", Value::Word),
    ("Acquire::Check-Valid-Until", Value::Bool),
    ("Acquire::http::Proxy", Value::Url),
    ("Acquire::https::Proxy", Value::Url),
    ("APT::Install-Recommends", Value::Bool),
    ("APT::Install-Suggests", Value::Bool),
    ("APT::Get::Assume-Yes", Value::Bool),
    ("Dpkg::Use-Pty", Value::Bool),
];

/// Keys of dockerd's `/etc/docker/daemon.json` whose value is a plain value.
pub(super) const DOCKER: &[(&str, Value)] = &[
    ("log-driver", Value::Word),
    ("storage-driver", Value::Word),
    ("max-concurrent-downloads", Value::Number),
    ("max-concurrent-uploads", Value::Number),
    ("mtu", Value::Number),
];

/// daemon.json keys whose value is a list of mirror URLs.
pub(super) const DOCKER_URLS: &[&str] = &["registry-mirrors"];

/// daemon.json keys whose value is an object of plain words or numbers (`log-opts`), or of
/// booleans (`features`).
pub(super) const DOCKER_WORDS: &[&str] = &["log-opts"];
pub(super) const DOCKER_FLAGS: &[&str] = &["features"];

/// daemon.json keys whose value is a list of IPv4 addresses (DNS servers: dockerd sends queries
/// there and runs nothing).
pub(super) const DOCKER_ADDRESSES: &[&str] = &["dns"];
