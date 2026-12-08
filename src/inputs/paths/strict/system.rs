//! Files outside the checkout a step may write without keeping its later commands from being
//! read (#350): `/etc/hosts`, apt's pin priorities, and a few files whose content cigen reads in
//! full and allows line by line, since apt and dockerd can be told to run a program from them.
//!
//! - `/etc/hosts` and `/etc/apt/preferences.d/<name>` (pin priorities): any content.
//! - `/etc/apt/apt.conf.d/<name>`: `Key "value";` statements, each key on [`keys::APT`].
//! - `/etc/apt/sources.list.d/<name>.list`: `deb` and `deb-src` lines with an allowed URL
//!   ([`url`]), a suite and components, and no `[…]` options.
//! - `/etc/apt/apt-mirrors.txt`: an allowed URL a line, with `priority:N`.
//! - `/etc/docker/daemon.json`: a JSON object of the keys in [`keys`].
//!
//! The content cigen reads is what `printf` or `echo` of literal words prints, into a redirection
//! or through a pipe into `tee` (`printf '…' | sudo tee /etc/apt/apt-mirrors.txt`). Any other
//! content, and any other file outside the checkout, is a write a program may read
//! ([`super::written`]).

mod keys;

use keys::Value;

use super::lex::Word;

/// The file `text` names when it is one of the system files above, written plainly.
pub(super) fn listed(text: &str) -> Option<String> {
    const FILES: &[&str] = &[
        "/etc/hosts",
        "/etc/apt/apt-mirrors.txt",
        "/etc/docker/daemon.json",
    ];
    const DIRECTORIES: &[&str] = &[
        "/etc/apt/sources.list.d/",
        "/etc/apt/apt.conf.d/",
        "/etc/apt/preferences.d/",
    ];
    if FILES.contains(&text) {
        return Some(text.to_string());
    }
    let name = DIRECTORIES
        .iter()
        .find_map(|directory| text.strip_prefix(directory))?;
    let plain = name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c));
    (plain && !name.is_empty() && !name.starts_with('.')).then(|| text.to_string())
}

/// Whether writing `content` (None: content cigen didn't see) to the system file `path` leaves
/// every program alone.
pub(super) fn harmless(path: &str, content: Option<&str>) -> bool {
    if path == "/etc/hosts" || path.starts_with("/etc/apt/preferences.d/") {
        return true;
    }
    let Some(content) = content else {
        return false;
    };
    if path.starts_with("/etc/apt/apt.conf.d/") {
        apt_conf(content)
    } else if path.starts_with("/etc/apt/sources.list.d/") {
        path.ends_with(".list") && sources(content)
    } else if path == "/etc/apt/apt-mirrors.txt" {
        mirrors(content)
    } else if path == "/etc/docker/daemon.json" {
        daemon(content)
    } else {
        false
    }
}

/// What `name` with `args` prints when it's `printf` or `echo` of literal words, as bash runs
/// it; None for anything else (an expansion, an escape or conversion this doesn't read).
pub(super) fn printed(name: &str, args: &[Word]) -> Option<String> {
    let visible = args
        .iter()
        .all(|word| !word.expands && !word.glob && !word.braced && word.expansions.is_empty());
    if !visible {
        return None;
    }
    let texts: Vec<&str> = args.iter().map(|word| word.text.as_str()).collect();
    match name {
        "printf" => printf(&texts),
        "echo" => {
            // `sh` may be dash, whose `echo` reads escapes: none is read.
            let words: Vec<&str> = (texts.iter().copied())
                .skip_while(|text| *text == "-n" || *text == "-E")
                .collect();
            if texts
                .iter()
                .any(|text| text.contains('\\') || *text == "-e")
            {
                return None;
            }
            let newline = if texts.contains(&"-n") { "" } else { "\n" };
            Some(format!("{}{newline}", words.join(" ")))
        }
        _ => None,
    }
}

/// `printf FORMAT ARG…` with `\n`, `\t`, `\\`, `%s` and `%%`, each `%s` taking one argument.
fn printf(texts: &[&str]) -> Option<String> {
    let (format, mut args) = texts.split_first()?;
    if format.starts_with('-') {
        return None;
    }
    let mut out = String::new();
    let mut chars = format.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => out.push(match chars.next()? {
                'n' => '\n',
                't' => '\t',
                '\\' => '\\',
                _ => return None,
            }),
            '%' => match chars.next()? {
                '%' => out.push('%'),
                's' => {
                    let (arg, rest) = args.split_first()?;
                    out.push_str(arg);
                    args = rest;
                }
                _ => return None,
            },
            c => out.push(c),
        }
    }
    // Left over arguments run the format again.
    args.is_empty().then_some(out)
}

/// Whether `value` is a plain word: letters, digits, `-` and `_`.
fn word(value: &str) -> bool {
    !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Whether `value` is what `kind` allows.
fn allowed(kind: Value, value: &str) -> bool {
    match kind {
        Value::Number => !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()),
        Value::Bool => matches!(
            value.to_ascii_lowercase().as_str(),
            "true" | "false" | "yes" | "no" | "1" | "0"
        ),
        Value::Word => word(value),
        Value::Url => url(value),
    }
}

/// Whether `text` is an `http` or `https` URL whose host is a domain name: not `localhost`, not
/// an address (a loopback or private one may be served from the checkout), with no user part,
/// and with nothing but path characters after it.
pub(super) fn url(text: &str) -> bool {
    let Some(rest) = text
        .strip_prefix("https://")
        .or_else(|| text.strip_prefix("http://"))
    else {
        return false;
    };
    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let (host, port) = authority.split_once(':').unwrap_or((authority, ""));
    let host = host.to_ascii_lowercase();
    let labels: Vec<&str> = host.split('.').collect();
    let named = labels.len() > 1
        && labels.iter().all(|label| {
            !label.is_empty() && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        })
        && labels
            .last()
            .is_some_and(|tld| tld.chars().any(|c| c.is_ascii_alphabetic()));
    let local = host == "localhost" || host.ends_with(".localhost");
    let port = port.bytes().all(|b| b.is_ascii_digit());
    let path = path
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "/-._~%+".contains(c));
    named && !local && port && path
}

/// apt.conf statements: `Key "value";` or `Key value;`, each key on [`keys::APT`]. No group,
/// comment or directive (`#include`).
fn apt_conf(content: &str) -> bool {
    // A comment, a group or a directive makes a key that isn't on the list (`//`, `Acquire {`,
    // `#include`), and anything after a value makes a value its kind refuses.
    let statements: Vec<&str> = content.split(';').map(str::trim).collect();
    let (last, statements) = statements.split_last().expect("split gives one part");
    last.is_empty()
        && !statements.is_empty()
        && statements.iter().all(|statement| {
            let Some((key, value)) = statement.split_once(char::is_whitespace) else {
                return false;
            };
            let value = value.trim();
            let value = value
                .strip_prefix('"')
                .and_then(|value| value.strip_suffix('"'))
                .unwrap_or(value);
            !value.contains('"')
                && keys::APT
                    .iter()
                    .any(|(name, kind)| name.eq_ignore_ascii_case(key) && allowed(*kind, value))
        })
}

/// Lines of the content, without blank ones and `#` comments.
fn lines(content: &str) -> impl Iterator<Item = &str> {
    content
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
}

/// One-line sources: `deb URL SUITE COMPONENT…` or `deb-src …`, with no `[…]` options (which
/// can trust any repository) and a named suite (`./` is a flat repository).
fn sources(content: &str) -> bool {
    let suite = |text: &str| {
        !text.starts_with('.')
            && text
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    };
    let mut any = false;
    let all = lines(content).all(|line| {
        any = true;
        let parts: Vec<&str> = line.split_whitespace().collect();
        matches!(parts.as_slice(), ["deb" | "deb-src", address, distribution, components @ ..]
            if url(address) && suite(distribution) && !components.is_empty()
                && components.iter().all(|component| suite(component)))
    });
    any && all
}

/// apt's mirror list: an allowed URL a line, then `priority:N` at most.
fn mirrors(content: &str) -> bool {
    let mut any = false;
    let all = lines(content).all(|line| {
        any = true;
        let parts: Vec<&str> = line.split_whitespace().collect();
        match parts.as_slice() {
            [address] => url(address),
            [address, priority] => {
                url(address)
                    && priority
                        .strip_prefix("priority:")
                        .is_some_and(|n| allowed(Value::Number, n))
            }
            _ => false,
        }
    });
    any && all
}

/// dockerd's daemon.json: an object of the keys in [`keys`] with the values they allow.
fn daemon(content: &str) -> bool {
    use serde_json::Value as Json;
    let Ok(Json::Object(object)) = serde_json::from_str::<Json>(content) else {
        return false;
    };
    object.iter().all(|(key, value)| {
        let key = key.as_str();
        if let Some((_, kind)) = keys::DOCKER.iter().find(|(name, _)| *name == key) {
            return match value {
                Json::String(text) => allowed(*kind, text),
                Json::Number(number) => matches!(kind, Value::Number) && number.is_u64(),
                _ => false,
            };
        }
        let strings = |test: &dyn Fn(&str) -> bool| {
            value
                .as_array()
                .is_some_and(|items| items.iter().all(|item| item.as_str().is_some_and(test)))
        };
        if keys::DOCKER_URLS.contains(&key) {
            return strings(&url);
        }
        if keys::DOCKER_ADDRESSES.contains(&key) {
            return strings(&|text| {
                let parts: Vec<&str> = text.split('.').collect();
                parts.len() == 4 && parts.iter().all(|part| part.parse::<u8>().is_ok())
            });
        }
        let members = |test: &dyn Fn(&Json) -> bool| {
            value
                .as_object()
                .is_some_and(|members| members.iter().all(|(name, item)| word(name) && test(item)))
        };
        if keys::DOCKER_WORDS.contains(&key) {
            return members(&|item| item.as_str().is_some_and(word) || item.is_u64());
        }
        if keys::DOCKER_FLAGS.contains(&key) {
            return members(&Json::is_boolean);
        }
        false
    })
}
