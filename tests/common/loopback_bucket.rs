//! One in-memory object-store bucket over HTTP on a loopback port, for a `blob-s3` server
//! under test. It answers the requests the chunk store makes to store and read a chunk:
//! PUT, HEAD and GET of `/<bucket>/<key>`; any other request is refused.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const BUCKET: &str = "one-store-chunks";
const ACCESS_KEY: &str = "loopback-bucket-access";
const SECRET_KEY: &str = "loopback-bucket-secret";

#[derive(Default)]
struct Objects {
    by_key: Mutex<HashMap<String, Vec<u8>>>,
    reads: AtomicUsize,
}

/// The running bucket. It serves until the test process exits.
pub struct LoopbackBucket {
    endpoint: String,
    objects: Arc<Objects>,
}

impl LoopbackBucket {
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind the bucket");
        let endpoint = format!("http://{}", listener.local_addr().expect("bucket address"));
        let objects = Arc::new(Objects::default());
        let served = Arc::clone(&objects);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let objects = Arc::clone(&served);
                std::thread::spawn(move || answer(stream, &objects));
            }
        });
        Self { endpoint, objects }
    }

    /// The settings that make a server store its chunks here.
    pub fn server_settings(&self) -> Vec<(&'static str, String)> {
        vec![
            ("MEDULLA_BLOB_S3_BUCKET", BUCKET.to_string()),
            ("AWS_ENDPOINT", self.endpoint.clone()),
            ("AWS_REGION", "us-east-1".to_string()),
            ("AWS_ACCESS_KEY_ID", ACCESS_KEY.to_string()),
            ("AWS_SECRET_ACCESS_KEY", SECRET_KEY.to_string()),
            ("AWS_ALLOW_HTTP", "true".to_string()),
        ]
    }

    /// Whether one stored object is exactly `bytes`.
    pub fn holds(&self, bytes: &[u8]) -> bool {
        let objects = self.objects.by_key.lock().expect("bucket objects");
        objects.values().any(|object| object == bytes)
    }

    /// How many object bodies were read.
    pub fn reads(&self) -> usize {
        self.objects.reads.load(Ordering::SeqCst)
    }
}

/// Answer the one request of a connection, then close it.
fn answer(stream: TcpStream, objects: &Objects) {
    let mut reader = BufReader::new(stream);
    let mut request = String::new();
    reader.read_line(&mut request).expect("request line");
    let mut parts = request.split_whitespace();
    let (method, target) = (
        parts.next().unwrap_or_default().to_string(),
        parts.next().unwrap_or_default().to_string(),
    );
    let (mut length, mut signed) = (0, false);
    loop {
        let mut header = String::new();
        reader.read_line(&mut header).expect("request header");
        let Some((name, value)) = header.trim_end().split_once(':') else {
            break;
        };
        match name.to_ascii_lowercase().as_str() {
            "content-length" => length = value.trim().parse().expect("content length"),
            "authorization" => signed = value.contains(ACCESS_KEY),
            _ => {}
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).expect("request body");

    let key = target.strip_prefix(&format!("/{BUCKET}/"));
    let (status, reply) = match (signed, method.as_str(), key) {
        (false, ..) => ("403 Forbidden", Vec::new()),
        (true, "PUT", Some(key)) => {
            let mut stored = objects.by_key.lock().expect("bucket objects");
            stored.insert(key.to_string(), body);
            ("200 OK", Vec::new())
        }
        (true, "GET" | "HEAD", Some(key)) => {
            let stored = objects.by_key.lock().expect("bucket objects");
            match stored.get(key) {
                Some(object) => {
                    if method == "GET" {
                        objects.reads.fetch_add(1, Ordering::SeqCst);
                    }
                    ("200 OK", object.clone())
                }
                None => ("404 Not Found", Vec::new()),
            }
        }
        _ => ("501 Not Implemented", Vec::new()),
    };
    let mut stream = reader.into_inner();
    let head = format!(
        "HTTP/1.1 {status}\r\ncontent-length: {}\r\netag: \"loopback\"\r\n\
         last-modified: Thu, 01 Jan 1970 00:00:00 GMT\r\nconnection: close\r\n\r\n",
        reply.len()
    );
    stream.write_all(head.as_bytes()).expect("reply head");
    if method == "GET" {
        stream.write_all(&reply).expect("reply body");
    }
}
