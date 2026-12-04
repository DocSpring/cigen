//! A reference pass-record store for tests: an HTTP server on a random localhost port that
//! speaks the protocol in DIRECTION.md (`POST /v1/lookup`, `POST /v1/record`), decides scopes
//! from OIDC tokens it minted itself, and can be switched into the ways a real store fails.
//!
//! ```ignore
//! let store = PassStore::start()?;
//! let mut sim = Simulator::new(repo.path())?;
//! sim.oidc_provider(store.oidc()); // jobs with `id-token: write` get tokens from the store
//! sim.runner_env("CIGEN_STORE_URL", store.url());
//! store.set_mode(Mode::Down);
//! ```
//!
//! Test-only: tokens are opaque strings the store remembers, not signed JWTs.

mod http;
mod store;

pub use store::{AUDIENCE, MAX_LOOKUP_KEYS, Pass};

use anyhow::Result;
use cigen_mockci::{OidcClaims, OidcGrant, OidcProvider};
use http::Response;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;
use store::State;

/// How the store answers `/v1/` requests. The token endpoint (GitHub's, not the store's)
/// always works.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Normal,
    /// Closes each connection without answering, like a store that's gone.
    Down,
    /// Waits this long, then answers normally.
    Slow(Duration),
    /// Answers 200 with a body that isn't JSON.
    Garbage,
    /// Answers 500.
    Error,
}

struct Shared {
    state: Mutex<State>,
    mode: Mutex<Mode>,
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

    /// The branch whose pushes are trusted (default `main`).
    pub fn set_default_branch(&self, repository_id: u64, branch: &str) {
        self.state().set_default_branch(repository_id, branch);
    }

    /// Trusts pushes to `git_ref` too, as an account's trusted refs (release branches).
    pub fn trust_ref(&self, repository_id: u64, git_ref: &str) {
        self.state().trust_ref(repository_id, git_ref);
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

impl OidcProvider for StoreOidc {
    fn grant(&self, claims: &OidcClaims) -> OidcGrant {
        let (id, request_token) = self.shared.state.lock().unwrap().grant(claims);
        OidcGrant {
            request_url: format!("{}/_oidc/{id}?api-version=2.0", self.url),
            request_token,
        }
    }
}

fn serve(mut stream: TcpStream, shared: &Shared) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let Ok(request) = http::read_request(&mut stream) else {
        return;
    };
    if request.path().starts_with("/v1/") {
        let mode = *shared.mode.lock().unwrap();
        match mode {
            Mode::Normal => {}
            Mode::Down => return,
            Mode::Slow(delay) => std::thread::sleep(delay),
            Mode::Garbage => {
                let garbage = Response {
                    status: 200,
                    content_type: "text/html",
                    body: b"<html>502 Bad Gateway</html>".to_vec(),
                };
                let _ = garbage.write(&mut stream);
                return;
            }
            Mode::Error => {
                let _ = Response::error(500, "store error").write(&mut stream);
                return;
            }
        }
    }
    let response = shared.state.lock().unwrap().handle(&request);
    let _ = response.write(&mut stream);
}
