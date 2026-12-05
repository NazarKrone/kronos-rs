// Copyright (C) 2026 Nazar
// SPDX-License-Identifier: AGPL-3.0-only

//! A tiny HTTP server on 127.0.0.1 for the tests. It answers each connection
//! with the next canned response and records what was asked. No test of this
//! crate reaches any other host: `post_json` refuses every base but this one.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// One answer of the mock.
pub(crate) enum Canned {
    Reply {
        status: u16,
        headers: Vec<(String, String)>,
        body: String,
    },
    /// Reads the whole request, then closes the socket without a word.
    CloseAfterBody,
}

impl Canned {
    /// A 200 answer with a JSON body.
    pub(crate) fn ok(body: &str) -> Canned {
        Canned::status(200, body)
    }

    pub(crate) fn status(status: u16, body: &str) -> Canned {
        Canned::Reply {
            status,
            headers: Vec::new(),
            body: body.to_string(),
        }
    }
}

/// One recorded request.
#[derive(Clone, Debug)]
pub(crate) struct Seen {
    pub path: String,
    pub body: String,
    pub content_type: Option<String>,
}

pub(crate) struct MockServer {
    port: u16,
    seen: Arc<Mutex<Vec<Seen>>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl MockServer {
    pub(crate) fn start(responses: Vec<Canned>) -> MockServer {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind 127.0.0.1");
        let port = listener.local_addr().expect("local addr").port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (seen2, stop2) = (seen.clone(), stop.clone());
        let thread = std::thread::spawn(move || serve(listener, responses, seen2, stop2));
        MockServer {
            port,
            seen,
            stop,
            thread: Some(thread),
        }
    }

    /// "http://127.0.0.1:<port>"
    pub(crate) fn base(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// (path, raw body) of every request, in order.
    pub(crate) fn requests(&self) -> Vec<(String, String)> {
        self.seen().into_iter().map(|s| (s.path, s.body)).collect()
    }

    pub(crate) fn seen(&self) -> Vec<Seen> {
        self.seen.lock().expect("seen lock").clone()
    }
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wakes the blocking accept so the thread sees the flag.
        let _ = TcpStream::connect(("127.0.0.1", self.port));
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn serve(
    listener: TcpListener,
    responses: Vec<Canned>,
    seen: Arc<Mutex<Vec<Seen>>>,
    stop: Arc<AtomicBool>,
) {
    let mut queue = responses.into_iter();
    for conn in listener.incoming() {
        if stop.load(Ordering::SeqCst) {
            return;
        }
        let Ok(mut stream) = conn else { continue };
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let Some(req) = read_request(&mut stream) else {
            continue;
        };
        seen.lock().expect("seen lock").push(req);
        match queue.next() {
            Some(Canned::Reply {
                status,
                headers,
                body,
            }) => write_reply(&mut stream, status, &headers, &body),
            Some(Canned::CloseAfterBody) => drop(stream),
            None => write_reply(&mut stream, 500, &[], "no canned answer left"),
        }
    }
}

fn read_request(stream: &mut TcpStream) -> Option<Seen> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let head_end = loop {
        if let Some(i) = find(&buf, b"\r\n\r\n") {
            break i + 4;
        }
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let path = head.split_whitespace().nth(1)?.to_string();
    let header = |name: &str| {
        head.lines().find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.trim()
                .eq_ignore_ascii_case(name)
                .then(|| v.trim().to_string())
        })
    };
    let len: usize = header("content-length").and_then(|v| v.parse().ok())?;
    while buf.len() < head_end + len {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let body = String::from_utf8_lossy(&buf[head_end..head_end + len]).to_string();
    Some(Seen {
        path,
        body,
        content_type: header("content-type"),
    })
}

fn write_reply(stream: &mut TcpStream, status: u16, headers: &[(String, String)], body: &str) {
    let mut out = format!(
        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (k, v) in headers {
        out.push_str(&format!("{k}: {v}\r\n"));
    }
    out.push_str("\r\n");
    out.push_str(body);
    let _ = stream.write_all(out.as_bytes());
    let _ = stream.flush();
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}
