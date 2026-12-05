//! A fake container registry on `127.0.0.1`, as the OCI distribution spec has one answer a
//! manifest HEAD: a `401` with a Bearer challenge, an anonymous token, then the tag's digest in
//! `Docker-Content-Digest`. A test moves the tag by setting a new digest, or stops the registry.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

pub struct FakeRegistry {
    /// `127.0.0.1:<port>`, the registry part of an image reference.
    pub host: String,
    state: Arc<Mutex<State>>,
}

struct State {
    digest: String,
    up: bool,
    heads: usize,
    /// What an authorized manifest HEAD answers, other than its digest.
    answer: Answer,
    /// The `Accept` header of each manifest HEAD.
    accepts: Vec<String>,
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
        let listener = TcpListener::bind(address).ok()?;
        let port = listener.local_addr().unwrap().port();
        Some(Self::serve(listener, format!("localhost:{port}"), digest))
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
                }
                let mut state = shared.lock().unwrap();
                let response = if !state.up {
                    "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        .to_string()
                } else if request_line.starts_with("GET /token") && state.answer == Answer::NoToken
                {
                    "HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        .to_string()
                } else if request_line.starts_with("GET /token") {
                    let body = format!("{{\"token\":\"{TOKEN}\"}}");
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                } else if request_line.starts_with("HEAD /v2/") && !authorized {
                    let scope = request_line
                        .split_whitespace()
                        .nth(1)
                        .and_then(|path| path.strip_prefix("/v2/"))
                        .and_then(|path| path.split("/manifests/").next())
                        .unwrap_or_default()
                        .to_string();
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
        Self { host, state }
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
