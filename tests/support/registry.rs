//! A fake container registry on `127.0.0.1`, as the OCI distribution spec has one answer a
//! manifest HEAD: a `401` with a Bearer challenge, an anonymous token, then the tag's digest in
//! `Docker-Content-Digest`. A test moves the tag by setting a new digest, or stops the registry.
//! A private registry ([`FakeRegistry::require_login`]) gives a token only for its login, or
//! asks for the login itself with a Basic challenge ([`FakeRegistry::basic_only`]).

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

pub struct FakeRegistry {
    /// `127.0.0.1:<port>`, the registry part of an image reference.
    pub host: String,
    state: Arc<Mutex<State>>,
    /// For a registry on `[::1]` named `localhost`: `127.0.0.1` on the same port, bound but never
    /// listening, for the registry's lifetime. A connection there is refused, so a client that
    /// tries IPv4 first falls back to IPv6, and no other test's server can take the port and
    /// answer in the registry's place.
    _ipv4_refuser: Option<socket2::Socket>,
}

struct State {
    digest: String,
    up: bool,
    heads: usize,
    /// What an authorized manifest HEAD answers, other than its digest.
    answer: Answer,
    /// The `Accept` header of each manifest HEAD.
    accepts: Vec<String>,
    /// The `Authorization: Basic` value it takes, when it's private.
    login: Option<String>,
    /// It asks for the login on the manifest HEAD (`WWW-Authenticate: Basic`), with no token
    /// service.
    basic: bool,
    /// The Bearer challenge's realm, when it isn't this registry's own `/token`.
    realm: Option<String>,
}

/// How the registry answers an authorized manifest HEAD.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Answer {
    /// `200` with the digest.
    Digest,
    /// This status, and no digest.
    Status(u16),
    /// `200` with no `Docker-Content-Digest` header.
    NoDigestHeader,
    /// The token service refuses an anonymous token (`401`), as for a private image.
    NoToken,
}

const TOKEN: &str = "anonymous-token";

impl FakeRegistry {
    /// A registry whose every tag points to `digest`.
    pub fn start(digest: &str) -> Self {
        Self::start_on("127.0.0.1:0", digest)
    }

    /// A registry listening on `address` (`[::1]:0` for IPv6 only), named in references as
    /// `localhost:<port>`, or `None` if this machine can't listen there.
    pub fn start_on_localhost(address: &str, digest: &str) -> Option<Self> {
        // Ports are per address family, so the IPv6 port may be taken on `127.0.0.1`: then pick
        // another.
        for _ in 0..100 {
            let listener = TcpListener::bind(address).ok()?;
            let port = listener.local_addr().unwrap().port();
            let Some(refuser) = refuse_on_ipv4(port) else {
                continue;
            };
            let mut registry = Self::serve(listener, format!("localhost:{port}"), digest);
            registry._ipv4_refuser = Some(refuser);
            return Some(registry);
        }
        panic!("no port free on both `127.0.0.1` and {address} after 100 tries");
    }

    fn start_on(address: &str, digest: &str) -> Self {
        let listener = TcpListener::bind(address).unwrap();
        let host = listener.local_addr().unwrap().to_string();
        Self::serve(listener, host, digest)
    }

    fn serve(listener: TcpListener, host: String, digest: &str) -> Self {
        let state = Arc::new(Mutex::new(State {
            digest: digest.to_string(),
            up: true,
            heads: 0,
            answer: Answer::Digest,
            accepts: Vec::new(),
            login: None,
            basic: false,
            realm: None,
        }));
        let shared = state.clone();
        let realm = format!("http://{host}/token");
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut request_line = String::new();
                if reader.read_line(&mut request_line).is_err() {
                    continue;
                }
                let mut authorized = false;
                let mut basic = None;
                let mut accept = String::new();
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                        break;
                    }
                    let lower = line.to_ascii_lowercase();
                    if lower.starts_with(&format!("authorization: bearer {TOKEN}")) {
                        authorized = true;
                    }
                    if let Some(value) = lower.strip_prefix("accept:") {
                        accept = value.trim().to_string();
                    }
                    if lower.starts_with("authorization: basic ") {
                        basic = Some(line["authorization: basic ".len()..].trim().to_string());
                    }
                }
                let mut state = shared.lock().unwrap();
                let logged_in = state.login.is_some() && basic == state.login;
                if state.basic && logged_in {
                    authorized = true;
                }
                let response = if !state.up {
                    "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        .to_string()
                } else if request_line.starts_with("GET /token")
                    && (state.answer == Answer::NoToken || (state.login.is_some() && !logged_in))
                {
                    "HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        .to_string()
                } else if request_line.starts_with("GET /token") {
                    let body = format!("{{\"token\":\"{TOKEN}\"}}");
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                } else if request_line.starts_with("HEAD /v2/") && !authorized && state.basic {
                    "HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"fake\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string()
                } else if request_line.starts_with("HEAD /v2/") && !authorized {
                    let scope = request_line
                        .split_whitespace()
                        .nth(1)
                        .and_then(|path| path.strip_prefix("/v2/"))
                        .and_then(|path| path.split("/manifests/").next())
                        .unwrap_or_default()
                        .to_string();
                    let realm = state.realm.clone().unwrap_or_else(|| realm.clone());
                    format!(
                        "HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Bearer realm=\"{realm}\",service=\"fake\",scope=\"repository:{scope}:pull\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    )
                } else if request_line.starts_with("HEAD /v2/") {
                    state.heads += 1;
                    state.accepts.push(accept);
                    match state.answer {
                        Answer::Digest | Answer::NoToken => format!(
                            "HTTP/1.1 200 OK\r\nDocker-Content-Digest: {}\r\nContent-Type: application/vnd.oci.image.index.v1+json\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                            state.digest
                        ),
                        Answer::NoDigestHeader => "HTTP/1.1 200 OK\r\nContent-Type: application/vnd.oci.image.index.v1+json\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_string(),
                        // A refusal still names a digest: cigen must not take it.
                        Answer::Status(status) => format!(
                            "HTTP/1.1 {status} Refused\r\nDocker-Content-Digest: {}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                            state.digest
                        ),
                    }
                } else {
                    "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        .to_string()
                };
                drop(state);
                let _ = stream.write_all(response.as_bytes());
            }
        });
        Self {
            host,
            state,
            _ipv4_refuser: None,
        }
    }

    /// Moves every tag to `digest`.
    pub fn set_digest(&self, digest: &str) {
        self.state.lock().unwrap().digest = digest.to_string();
    }

    /// How it answers an authorized manifest HEAD from now on.
    pub fn answer(&self, answer: Answer) {
        self.state.lock().unwrap().answer = answer;
    }

    /// The `Accept` header of each manifest HEAD so far.
    pub fn accepts(&self) -> Vec<String> {
        self.state.lock().unwrap().accepts.clone()
    }

    /// Makes the registry private: its token service gives a token only to `username` and
    /// `password`, sent as HTTP Basic.
    pub fn require_login(&self, username: &str, password: &str) {
        use base64::Engine;
        let login =
            base64::engine::general_purpose::STANDARD.encode(format!("{username}:{password}"));
        self.state.lock().unwrap().login = Some(login);
    }

    /// Makes the registry ask for its login on the manifest HEAD itself (`WWW-Authenticate:
    /// Basic`), as some private registries do, instead of through a token service.
    pub fn basic_only(&self) {
        self.state.lock().unwrap().basic = true;
    }

    /// Moves the token service to plain `http` on this machine's own non-loopback address, where it
    /// gives a token to anyone. The requests it gets, each as its header lines, are returned;
    /// `None` when this machine has no such address.
    pub fn realm_over_the_network(&self) -> Option<Arc<Mutex<Vec<String>>>> {
        let probe = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
        // No packet is sent: connecting a UDP socket only picks the route's local address.
        probe.connect("192.0.2.1:9").ok()?;
        let ip = probe.local_addr().ok()?.ip();
        if ip.is_loopback() || ip.is_unspecified() {
            return None;
        }
        let listener = TcpListener::bind((ip, 0)).ok()?;
        let address = listener.local_addr().ok()?;
        let seen = Arc::new(Mutex::new(Vec::new()));
        let recorded = seen.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut request = String::new();
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                        break;
                    }
                    request.push_str(&line);
                }
                recorded.lock().unwrap().push(request);
                let body = format!("{{\"token\":\"{TOKEN}\"}}");
                let _ = stream.write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                );
            }
        });
        self.state.lock().unwrap().realm = Some(format!("http://{address}/token"));
        Some(seen)
    }

    /// Makes every request fail (`503`), as a registry that's down.
    pub fn stop(&self) {
        self.state.lock().unwrap().up = false;
    }

    /// How many authorized manifest HEADs it answered.
    pub fn heads(&self) -> usize {
        self.state.lock().unwrap().heads
    }
}

/// A digest made of one repeated hex digit, for tests.
pub fn digest(digit: char) -> String {
    format!("sha256:{}", digit.to_string().repeat(64))
}

/// A socket bound to `127.0.0.1:port` that never listens, or `None` if the port is taken there.
fn refuse_on_ipv4(port: u16) -> Option<socket2::Socket> {
    use socket2::{Domain, Socket, Type};
    let socket = Socket::new(Domain::IPV4, Type::STREAM, None).ok()?;
    let address = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    socket.bind(&address.into()).ok()?;
    Some(socket)
}
