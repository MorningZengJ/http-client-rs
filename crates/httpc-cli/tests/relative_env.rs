//! End-to-end regression: an environment file above the **current
//! working directory** must be visible when the `.http` path is
//! relative.
//!
//! `httpc run req.http -e dev` is spawned with its working directory set
//! to `<root>/sub`; `http-client.env.json` lives in `<root>` (above the
//! CWD) and supplies the request URL. Before the fix the loader walked
//! `Path::parent()` lexically and stopped at the CWD, so the run failed
//! with an undefined variable.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "httpc-cli-relative-env-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn write(&self, relative: &str, content: &str) -> PathBuf {
        let path = self.path.join(relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(&path, content).unwrap();
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn serve_one_request(listener: TcpListener) -> mpsc::Receiver<bool> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        listener.set_nonblocking(true).unwrap();
        // Generous under a loaded `cargo test --workspace` run; the CLI
        // itself connects immediately in isolation.
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    // Accepted sockets inherit the listener's non-blocking
                    // mode on Windows, so a single read can miss the request
                    // and the response would close the socket with unread
                    // data (forcing a reset under load). Block until the
                    // request headers arrive, like the in-crate TestServer.
                    stream.set_nonblocking(false).ok();
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                    let mut buffer = Vec::new();
                    let mut chunk = [0u8; 4096];
                    while !buffer.windows(4).any(|window| window == b"\r\n\r\n") {
                        match stream.read(&mut chunk) {
                            Ok(0) | Err(_) => break,
                            Ok(read) => buffer.extend_from_slice(&chunk[..read]),
                        }
                    }
                    let _ = stream.write_all(
                        b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
                    );
                    let _ = stream.flush();
                    let _ = tx.send(true);
                    return;
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    if Instant::now() >= deadline {
                        let _ = tx.send(false);
                        return;
                    }
                    thread::sleep(Duration::from_millis(20));
                }
                Err(_) => {
                    let _ = tx.send(false);
                    return;
                }
            }
        }
    });
    rx
}

#[test]
fn relative_http_path_sees_environment_above_the_cwd() {
    let root = TempDir::new();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();

    root.write(
        "http-client.env.json",
        &format!(r#"{{"dev":{{"host":"http://127.0.0.1:{port}"}}}}"#),
    );
    let http = root.write("sub/req.http", "### hit\nGET {{host}}/\n");

    let received = serve_one_request(listener);
    let output = Command::new(env!("CARGO_BIN_EXE_httpc"))
        .args(["run", "req.http", "-e", "dev"])
        .current_dir(http.parent().unwrap())
        .output()
        .expect("spawn httpc");

    assert!(
        output.status.success(),
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        received
            .recv_timeout(Duration::from_secs(25))
            .expect("server thread reported"),
        "the request never reached the test server"
    );
}
