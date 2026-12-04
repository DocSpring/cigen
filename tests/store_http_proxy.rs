//! A proxy in the environment never sees a token sent over plain HTTP to this machine. Its own
//! test binary, since it sets process-wide environment variables.

use cigen::store::{Auth, HttpStore, PassKey, PassStore as _, RunIdentity};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

/// A server that counts connections and answers each with `response`: `(url, connections)`.
fn listen(response: &'static str) -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let count = Arc::new(AtomicUsize::new(0));
    let counter = count.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            counter.fetch_add(1, Ordering::SeqCst);
            let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
            let _ = stream.read(&mut [0u8; 65536]);
            let _ = stream.write_all(response.as_bytes());
        }
    });
    (url, count)
}

#[test]
fn a_plain_http_store_on_this_machine_bypasses_the_environments_proxy() {
    let (store_url, store) = listen(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 13\r\nConnection: close\r\n\r\n{\"passed\":[]}",
    );
    let (proxy_url, proxy) = listen("HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\n\r\n");
    // SAFETY: this test binary has one test, so nothing else reads the environment meanwhile.
    unsafe {
        for name in ["HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"] {
            std::env::set_var(name, &proxy_url);
        }
        std::env::remove_var("NO_PROXY");
        std::env::remove_var("no_proxy");
    }
    let run = RunIdentity {
        event: "push".into(),
        git_ref: "refs/heads/main".into(),
        ..RunIdentity::default()
    };
    let key = PassKey::new(1, 0, "test", &"9f2c".repeat(16)).unwrap();
    let client = HttpStore::new(&store_url, Auth::Token("secret".into()));
    client.lookup(&run, &[key]).unwrap();
    assert_eq!(store.load(Ordering::SeqCst), 1);
    assert_eq!(proxy.load(Ordering::SeqCst), 0, "the proxy saw the token");
}
