//! The connector against a fake local server: no model is involved.

use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::mpsc,
};
use uncle_node::{
    model::{Model, OllamaModel},
    safety::Risk,
};

const T: std::time::Duration = std::time::Duration::from_secs(5);

fn fake(content: &'static str) -> (String, mpsc::Receiver<String>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for stream in l.incoming() {
            let mut s = stream.unwrap();
            let mut got = Vec::new();
            let mut buf = [0; 4096];
            while !complete(&got) {
                let n = s.read(&mut buf).unwrap();
                if n == 0 {
                    break;
                }
                got.extend_from_slice(&buf[..n]);
            }
            tx.send(String::from_utf8_lossy(&got).into_owned()).unwrap();
            let body = serde_json::json!({"message": {"content": content}}).to_string();
            write!(s, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()).unwrap();
        }
    });
    (url, rx)
}

fn complete(got: &[u8]) -> bool {
    let text = String::from_utf8_lossy(got);
    let Some((head, body)) = text.split_once("\r\n\r\n") else {
        return false;
    };
    let length = head
        .lines()
        .find_map(|l| {
            l.to_lowercase()
                .strip_prefix("content-length:")
                .map(str::trim)
                .map(str::to_owned)
        })
        .and_then(|v| v.parse::<usize>().ok());
    match length {
        Some(n) => body.len() >= n,
        None => body.ends_with("0\r\n\r\n"),
    }
}

#[test]
fn requests_are_schema_constrained_and_answers_parsed() {
    let (url, seen) = fake(r#"{"id":"suspected"}"#);
    let model = OllamaModel::new(&url, "test-model");
    assert_eq!(model.risk("x", T).unwrap(), Risk::Suspected);
    let request = seen.recv().unwrap();
    assert!(request.starts_with("POST /api/chat"));
    assert!(request.contains("\"enum\"") && request.contains("test-model"));
}

#[test]
fn extra_fields_and_dead_servers_are_errors() {
    let (url, _seen) = fake(r#"{"thoughts":[],"tool":"shell"}"#);
    assert!(OllamaModel::new(&url, "m").extract("x", T).is_err());
    assert!(OllamaModel::new("http://127.0.0.1:1", "m")
        .risk("x", T)
        .is_err());
}

#[test]
fn a_model_that_never_answers_is_abandoned_at_the_deadline() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let start = std::time::Instant::now();
    let model = OllamaModel::new(&url, "m");
    assert!(model
        .risk("x", std::time::Duration::from_millis(300))
        .is_err());
    assert!(start.elapsed() < T);
    drop(l);
}
