//! A test-only S3-compatible server on a random localhost port, for cigen's S3 pass store. It
//! checks every request's SigV4 signature (headers or a presigned URL) against two keys: `READ`,
//! which may only read, as a repository's read-only key, and `WRITE`, which may also write, as
//! the key in the environment only a trusted push's gate can name. It keeps objects in memory,
//! in one bucket, and can be switched into the ways a real store fails.
//!
//! ```ignore
//! let s3 = FakeS3::start()?;
//! s3.endpoint(); // http://127.0.0.1:<port>, path-style, bucket `BUCKET`
//! s3.set_mode(Mode::ServerError);
//! s3.objects(); // what's stored, by key
//! ```

use anyhow::{Context, Result};
use bytes::Bytes;
use futures::TryStreamExt as _;
use hyper_util::rt::{TokioExecutor, TokioIo};
use hyper_util::server::conn::auto::Builder as ConnBuilder;
use s3s::auth::SimpleAuth;
use s3s::dto::{GetObjectInput, GetObjectOutput, PutObjectInput, PutObjectOutput, StreamingBlob};
use s3s::service::S3ServiceBuilder;
use s3s::{S3, S3Request, S3Response, S3Result, s3_error};
use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The one bucket the server holds.
pub const BUCKET: &str = "passes";
/// The region it signs for.
pub const REGION: &str = "us-east-1";
/// A key that may read and never write: `(access key id, secret)`.
pub const READ: (&str, &str) = ("READKEY", "read-secret");
/// A key that may read and write.
pub const WRITE: (&str, &str) = ("WRITEKEY", "write-secret");

/// How the server answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Normal,
    /// Closes each connection without answering, like a store that's gone.
    Down,
    /// Answers every request after `SLOW`.
    Slow,
    /// Answers every request with a 500.
    ServerError,
    /// Answers every read with 403, as S3 does when the key may not read the object.
    Forbidden,
}

/// How long `Mode::Slow` waits before answering.
pub const SLOW: Duration = Duration::from_secs(5);

#[derive(Default)]
struct State {
    mode: Mutex<Option<Mode>>,
    objects: Mutex<BTreeMap<String, Bytes>>,
    reads: AtomicUsize,
    refused_writes: AtomicUsize,
}

impl State {
    fn mode(&self) -> Mode {
        self.mode.lock().unwrap().unwrap_or(Mode::Normal)
    }
}

pub struct FakeS3 {
    addr: SocketAddr,
    state: Arc<State>,
    _runtime: tokio::runtime::Runtime,
}

impl FakeS3 {
    pub fn start() -> Result<Self> {
        let state = Arc::new(State::default());
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .context("start the fake S3's runtime")?;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").context("bind the fake S3")?;
        let addr = listener.local_addr()?;
        listener.set_nonblocking(true)?;

        let mut auth = SimpleAuth::new();
        for (key, secret) in [READ, WRITE] {
            auth.register(key.to_string(), secret.into());
        }
        let mut builder = S3ServiceBuilder::new(Store(state.clone()));
        builder.set_auth(auth);
        builder.set_access(Access(state.clone()));
        let service = builder.build();

        let serving = state.clone();
        runtime.spawn(async move {
            let listener = tokio::net::TcpListener::from_std(listener).expect("listen");
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    continue;
                };
                if serving.mode() == Mode::Down {
                    drop(stream);
                    continue;
                }
                let service = service.clone();
                tokio::spawn(async move {
                    let _ = ConnBuilder::new(TokioExecutor::new())
                        .serve_connection(TokioIo::new(stream), service)
                        .await;
                });
            }
        });
        Ok(Self {
            addr,
            state,
            _runtime: runtime,
        })
    }

    /// The server's endpoint, for path-style requests: `http://127.0.0.1:<port>`.
    pub fn endpoint(&self) -> String {
        format!("http://{}", self.addr)
    }

    pub fn set_mode(&self, mode: Mode) {
        *self.state.mode.lock().unwrap() = Some(mode);
    }

    /// Every object, by key.
    pub fn objects(&self) -> BTreeMap<String, Bytes> {
        self.state.objects.lock().unwrap().clone()
    }

    /// Stores `body` at `key` directly, as anyone with the write key could.
    pub fn put(&self, key: &str, body: &[u8]) {
        self.state
            .objects
            .lock()
            .unwrap()
            .insert(key.to_string(), Bytes::copy_from_slice(body));
    }

    /// How many reads the server has answered or refused.
    pub fn reads(&self) -> usize {
        self.state.reads.load(Ordering::SeqCst)
    }

    /// How many writes it refused for the read key.
    pub fn refused_writes(&self) -> usize {
        self.state.refused_writes.load(Ordering::SeqCst)
    }
}

/// The bucket's objects.
struct Store(Arc<State>);

impl Store {
    async fn answer(&self) -> S3Result<()> {
        match self.0.mode() {
            Mode::Slow => tokio::time::sleep(SLOW).await,
            Mode::ServerError => return Err(s3_error!(InternalError)),
            _ => {}
        }
        Ok(())
    }
}

#[async_trait::async_trait]
impl S3 for Store {
    async fn get_object(
        &self,
        req: S3Request<GetObjectInput>,
    ) -> S3Result<S3Response<GetObjectOutput>> {
        self.0.reads.fetch_add(1, Ordering::SeqCst);
        self.answer().await?;
        if self.0.mode() == Mode::Forbidden {
            return Err(s3_error!(AccessDenied));
        }
        if req.input.bucket != BUCKET {
            return Err(s3_error!(NoSuchBucket));
        }
        let body = self.0.objects.lock().unwrap().get(&req.input.key).cloned();
        let Some(body) = body else {
            return Err(s3_error!(NoSuchKey));
        };
        Ok(S3Response::new(GetObjectOutput {
            content_length: Some(body.len() as i64),
            body: Some(StreamingBlob::from_bytes(body)),
            ..Default::default()
        }))
    }

    async fn put_object(
        &self,
        req: S3Request<PutObjectInput>,
    ) -> S3Result<S3Response<PutObjectOutput>> {
        self.answer().await?;
        if req.input.bucket != BUCKET {
            return Err(s3_error!(NoSuchBucket));
        }
        let body = match req.input.body {
            Some(blob) => {
                let chunks: Vec<Bytes> = blob
                    .try_collect()
                    .await
                    .map_err(|_| s3_error!(IncompleteBody))?;
                Bytes::from(chunks.concat())
            }
            None => Bytes::new(),
        };
        self.0
            .objects
            .lock()
            .unwrap()
            .insert(req.input.key.clone(), body);
        Ok(S3Response::new(PutObjectOutput::default()))
    }
}

/// What each key may do: anonymous requests are refused (s3s's default check), and the read
/// key never writes, as an IAM policy with only
/// `s3:GetObject` would have it.
struct Access(Arc<State>);

#[async_trait::async_trait]
impl s3s::access::S3Access for Access {
    async fn put_object(&self, req: &mut S3Request<PutObjectInput>) -> S3Result<()> {
        let writer = req.credentials.as_ref().map(|c| c.access_key.as_str());
        if writer != Some(WRITE.0) {
            self.0.refused_writes.fetch_add(1, Ordering::SeqCst);
            return Err(s3_error!(AccessDenied, "this key may only read"));
        }
        Ok(())
    }
}
