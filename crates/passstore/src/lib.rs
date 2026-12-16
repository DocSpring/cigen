//! A reference pass-record store for tests: an HTTP server on a random localhost port that
//! speaks the protocol in DIRECTION.md (`POST /v1/lookup`, `POST /v1/record`), decides scopes
//! from OIDC tokens it minted itself, and can be switched into the ways a real store fails.
//!
//! ```ignore
//! let store = PassStore::start()?;
//! let mut sim = Simulator::new(repo.path())?;
//! sim.repository_ids(42, 7);
//! store.set_default_branch(42, "main"); // until then, nothing is trusted
//! sim.oidc_provider(store.oidc()); // jobs with `id-token: write` get tokens from the store
//! sim.runner_env("CIGEN_STORE_URL", store.url());
//! store.set_mode(Mode::Down);
//! ```
//!
//! Test-only: tokens are opaque random strings the store remembers, not signed JWTs, unless
//! `accept_signed_tokens` gives it a test key (`signed.rs`).

mod admin;
mod http;
pub mod signed;
mod store;
mod tokens;

pub use http::{MAX_HEAD, REQUEST_DEADLINE};
pub use store::{
    AUDIENCE, CircleciProject, MAX_LOOKUP_KEYS, Pass, RECORDING_EVENTS, Repository, Scope,
    valid_baseline_key, valid_key,
};

use anyhow::Result;
use cigen_mockci::{CircleciOidcClaims, OidcClaims, OidcGrant, OidcProvider};
use http::Response;
use serde_json::json;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;
use store::State;

/// How the store answers `/v1/` requests. The token endpoint (GitHub's, not the store's)
/// works in every mode but `OidcDown`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Normal,
    /// Closes each connection without answering, like a store that's gone.
    Down,
    /// Waits this long, then answers normally.
    Slow(Duration),
    /// Answers 200 with a body that isn't JSON.
    Garbage,
    /// Answers lookups 200 with a well-formed pass for the wrong thing: a valid key nobody asked
    /// about, with a `sha` and `ref`.
    WrongKey,
    /// Answers 500 with a body shaped exactly like a successful lookup: a trusted pass for every
    /// key asked about. Only a client that checks the status treats it as a miss.
    Error,
    /// Answers records 429, as a store over its quota or rate limit does. Lookups work.
    OverQuota,
    /// Answers records 200 with `{"recorded": false}`, the quota's other answer. Lookups work.
    NotRecorded,
    /// The token endpoint answers 500, as GitHub's does when it's down; `/v1/` works.
    OidcDown,
    /// Answers every record 201 `{"recorded": true}` without checking or keeping it, so only the
    /// client can be what stops a record it shouldn't send (`record_requests` counts them).
    AcceptAll,
}

struct Shared {
    state: Mutex<State>,
    mode: Mutex<Mode>,
    /// Requests to the token endpoint and to `/v1/record`, answered or not.
    token_requests: AtomicUsize,
    record_requests: AtomicUsize,
}

pub struct PassStore {
    url: String,
    address: SocketAddr,
    shared: Arc<Shared>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl PassStore {
    /// Starts the store on a free localhost port.
    pub fn start() -> Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let address = listener.local_addr()?;
        let shared = Arc::new(Shared {
            state: Mutex::new(State::default()),
            mode: Mutex::new(Mode::Normal),
            token_requests: AtomicUsize::new(0),
            record_requests: AtomicUsize::new(0),
        });
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let (shared, stop) = (shared.clone(), stop.clone());
            std::thread::spawn(move || {
                for stream in listener.incoming() {
                    if stop.load(Ordering::SeqCst) {
                        break;
                    }
                    if let Ok(stream) = stream {
                        let shared = shared.clone();
                        std::thread::spawn(move || serve(stream, &shared));
                    }
                }
            })
        };
        Ok(Self {
            url: format!("http://{address}"),
            address,
            shared,
            stop,
            thread: Some(thread),
        })
    }

    /// The base URL: the protocol's paths are relative to it.
    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn set_mode(&self, mode: Mode) {
        *self.shared.mode.lock().unwrap() = mode;
    }

    /// How many token requests jobs have sent, in any mode.
    pub fn token_requests(&self) -> usize {
        self.shared.token_requests.load(Ordering::SeqCst)
    }

    /// How many records clients have sent, in any mode.
    pub fn record_requests(&self) -> usize {
        self.shared.record_requests.load(Ordering::SeqCst)
    }

    /// The branch whose pushes are trusted. Until it's set, a repository has no trusted scope.
    pub fn set_default_branch(&self, repository_id: u64, branch: &str) {
        self.state().set_default_branch(repository_id, branch);
    }

    /// Makes the repository public: a lookup without a token that names it gets its trusted
    /// passes, as a fork pull request's does.
    pub fn set_public(&self, repository_id: u64) {
        self.state().set_public(repository_id);
    }

    /// Trusts pushes to `git_ref` too, as an account's trusted refs (release branches).
    pub fn trust_ref(&self, repository_id: u64, git_ref: &str) {
        self.state().trust_ref(repository_id, git_ref);
    }

    /// Serves a CircleCI project: tokens of its `project-id` must come from `org_id`'s issuer and
    /// build `repository` (`github.com/<org>/<repo>`, its `checkout-source` and
    /// `config-source`). The store refuses every other CircleCI token, a fork build's included.
    pub fn add_circleci_project(&self, org_id: &str, project_id: &str, repository: &str) {
        let project = CircleciProject {
            org_id: org_id.to_string(),
            repository: repository.to_string(),
        };
        self.state().add_circleci_project(project_id, project);
    }

    /// The branch whose pipelines a CircleCI project trusts: a job whose checkout and config both
    /// come from it. Until it's set, the project has no trusted scope.
    pub fn set_circleci_default_branch(&self, project_id: &str, branch: &str) {
        self.state().set_circleci_default_branch(project_id, branch);
    }

    /// Accepts tokens signed with `key` (`signed::sign`) besides its own, and opens
    /// `POST /_admin/repository` to callers holding `key`, as `cigen-store-conformance` needs.
    pub fn accept_signed_tokens(&self, key: &str) {
        self.state().tokens.signing_key = Some(key.to_string());
    }

    /// Every pass recorded, ordered by repository, scope and key.
    pub fn passes(&self) -> Vec<Pass> {
        self.state().passes()
    }

    /// An OIDC provider for `Simulator::oidc_provider`, minting tokens this store accepts.
    pub fn oidc(&self) -> StoreOidc {
        StoreOidc {
            url: self.url.clone(),
            shared: self.shared.clone(),
        }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.shared.state.lock().unwrap()
    }
}

impl Drop for PassStore {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wakes the accept loop so it sees `stop`.
        let _ = TcpStream::connect(self.address);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Issues token requests for jobs, served by the store's `/_oidc/` endpoint.
pub struct StoreOidc {
    url: String,
    shared: Arc<Shared>,
}

impl StoreOidc {
    fn grant_for(&self, claims: tokens::Claims) -> OidcGrant {
        let (id, request_token) = self.shared.state.lock().unwrap().tokens.grant(claims);
        OidcGrant {
            request_url: format!("{}/_oidc/{id}?api-version=2.0", self.url),
            request_token,
        }
    }
}

impl OidcProvider for StoreOidc {
    fn grant(&self, claims: &OidcClaims) -> OidcGrant {
        self.grant_for(tokens::Claims::Github(claims.clone()))
    }

    fn grant_circleci(&self, claims: &CircleciOidcClaims) -> Option<OidcGrant> {
        Some(self.grant_for(tokens::Claims::Circleci(claims.clone())))
    }

    fn revoke(&self, grant: &OidcGrant) {
        let mut state = self.shared.state.lock().unwrap();
        state.tokens.revoke(&grant.request_token);
    }
}

fn serve(mut stream: TcpStream, shared: &Shared) {
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let Ok(request) = http::read_request(&mut stream) else {
        return;
    };
    let path = request.path();
    if path.starts_with("/_oidc/") {
        shared.token_requests.fetch_add(1, Ordering::SeqCst);
    } else if path == "/v1/record" {
        shared.record_requests.fetch_add(1, Ordering::SeqCst);
    }
    let mode = *shared.mode.lock().unwrap();
    let failure = match mode {
        Mode::OidcDown if path.starts_with("/_oidc/") => {
            Some(Response::error(500, "the token service is down"))
        }
        _ if !path.starts_with("/v1/") => None,
        Mode::Normal | Mode::Slow(_) | Mode::OidcDown => None,
        Mode::AcceptAll if path == "/v1/record" => {
            Some(Response::json(201, &json!({ "recorded": true })))
        }
        Mode::Down => return,
        Mode::Garbage => Some(Response {
            status: 200,
            content_type: "text/html",
            body: b"<html>502 Bad Gateway</html>".to_vec(),
        }),
        Mode::WrongKey if path == "/v1/lookup" => Some(Response::json(
            200,
            &json!({ "passed": [{
                "key": format!("cigen/1/0/other/{}", "0".repeat(64)),
                "scope": "trusted",
                "sha": "0000000",
                "ref": "refs/heads/main",
            }] }),
        )),
        Mode::Error => Some(Response::json(500, &passes_for_every_key(&request.body))),
        Mode::OverQuota if path == "/v1/record" => Some(Response::error(429, "over quota")),
        Mode::NotRecorded if path == "/v1/record" => {
            Some(Response::json(200, &json!({ "recorded": false })))
        }
        Mode::WrongKey | Mode::OverQuota | Mode::NotRecorded | Mode::AcceptAll => None,
    };
    if let (Mode::Slow(delay), true) = (mode, path.starts_with("/v1/")) {
        std::thread::sleep(delay);
    }
    let response = match failure {
        Some(failure) => failure,
        None => shared.state.lock().unwrap().handle(&request),
    };
    let _ = response.write(&mut stream);
}

/// A successful lookup's body for every key in a request: what `Mode::Error` sends with its 500.
fn passes_for_every_key(body: &[u8]) -> serde_json::Value {
    let request: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
    let keys = request["keys"].as_array().cloned().unwrap_or_default();
    let passed: Vec<_> = keys
        .iter()
        .map(|key| json!({ "key": key, "scope": "trusted", "sha": "", "ref": "", "run_url": "" }))
        .collect();
    json!({ "passed": passed })
}
