//! A loopback HTTP server for the committed width fixtures.
//!
//! The server binds an ephemeral port on the loopback interface and serves only
//! the named files under `tests/fixtures/width`. It owns its listener thread;
//! dropping the guard asks the thread to stop and wakes the accept call, so a
//! failed assertion cannot leave a server or its port behind.

use std::{
    io::{BufRead as _, BufReader, Write as _},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use cap_std::{ambient_authority, fs::Dir};

/// A running fixture server.
pub(crate) struct FixtureServer {
    origin: String,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl FixtureServer {
    /// Starts a server for the fixture directory and returns its origin.
    pub(crate) fn start(root: PathBuf) -> std::io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        listener.set_nonblocking(true)?;
        let address = listener.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let stop_for_thread = Arc::clone(&stop);
        let thread = thread::spawn(move || serve(&listener, &root, &stop_for_thread));
        Ok(Self {
            origin: format!("http://{address}"),
            stop,
            thread: Some(thread),
        })
    }

    /// Returns the absolute URL of one fixture file.
    pub(crate) fn url(&self, name: &str) -> String { format!("{}/{name}", self.origin) }
}

impl Drop for FixtureServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(stripped) = self.origin.strip_prefix("http://")
            && let Ok(address) = stripped.parse()
        {
            // Waking the accept call lets the thread observe the stop flag.
            drop(TcpStream::connect_timeout(
                &address,
                Duration::from_millis(200),
            ));
        }
        if let Some(thread) = self.thread.take() {
            drop(thread.join());
        }
    }
}

fn serve(listener: &TcpListener, root: &Path, stop: &AtomicBool) {
    while !stop.load(Ordering::SeqCst) {
        match listener.accept() {
            Ok((stream, _address)) => {
                drop(handle(stream, root));
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(10));
            }
            Err(_) => return,
        }
    }
}

fn read_request(stream: &TcpStream) -> std::io::Result<String> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut request_line = String::new();
    reader.read_line(&mut request_line)?;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header)? == 0 || header.trim().is_empty() {
            break;
        }
    }
    Ok(request_line)
}

fn fixture_name(path: &str) -> Option<&str> {
    let name = path.trim_start_matches('/');
    if name.is_empty() {
        return None;
    }
    if name.contains('/') {
        return None;
    }
    Some(name)
}

fn handle(mut stream: TcpStream, root: &Path) -> std::io::Result<()> {
    drop(stream.set_read_timeout(Some(Duration::from_secs(5))));
    let request_line = read_request(&stream)?;
    let Some(path) = request_line.split_whitespace().nth(1) else {
        return respond(&mut stream, 400, "text/plain", b"bad request\n");
    };
    let Some(name) = fixture_name(path) else {
        return respond(&mut stream, 404, "text/plain", b"not found\n");
    };
    if name.contains("..") {
        return respond(&mut stream, 400, "text/plain", b"bad path\n");
    }
    let body =
        Dir::open_ambient_dir(root, ambient_authority()).and_then(|directory| directory.read(name));
    match body {
        Ok(contents) => respond(&mut stream, 200, "text/html; charset=utf-8", &contents),
        Err(_) => respond(&mut stream, 404, "text/plain", b"not found\n"),
    }
}

fn respond(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &[u8],
) -> std::io::Result<()> {
    let head = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: {content_type}\r\nContent-Length: \
         {}\r\nConnection: close\r\n\r\n",
        reason(status),
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}

const fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        _ => "Not Found",
    }
}
