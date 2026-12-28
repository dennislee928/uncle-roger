//! Webhook delivery against a fake receiver: retry, escalation, silence once
//! acknowledged, and nothing but ids in the body.

use ed25519_dalek::{Signer, SigningKey};
use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::mpsc,
    time::Duration,
};
use uncle_contracts::app::staff_digest;
use uncle_node::{
    notify::{deliver, Notify},
    vault::Vault,
};

fn receiver() -> (String, mpsc::Receiver<String>) {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/alert", l.local_addr().unwrap());
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for stream in l.incoming() {
            let mut s = stream.unwrap();
            let mut got = Vec::new();
            let mut buf = [0; 2048];
            // The body is one small JSON object.
            while !got.ends_with(b"}") {
                match s.read(&mut buf).unwrap() {
                    0 => break,
                    n => got.extend_from_slice(&buf[..n]),
                }
            }
            tx.send(String::from_utf8_lossy(&got).into_owned()).unwrap();
            s.write_all(b"HTTP/1.1 204 No Content\r\nconnection: close\r\n\r\n")
                .unwrap();
        }
    });
    (url, rx)
}

#[test]
fn alerts_are_retried_escalated_and_stop_once_acknowledged() {
    let dir = tempfile::tempdir().unwrap();
    Vault::init(dir.path(), "ward-a").unwrap();
    let vault = Vault::open(dir.path()).unwrap();
    let id = vault
        .open_review("0123456789abcdef", "SYNTHETIC summary")
        .unwrap();
    let (first, first_rx) = receiver();
    let (second, second_rx) = receiver();
    let mut to = Notify {
        primary: "http://127.0.0.1:1/down".into(),
        second: Some(second),
        ack_within: Duration::from_secs(3600),
    };
    deliver(&vault, &to).unwrap();
    assert!(second_rx.try_recv().is_err(), "escalated too early");

    // The failed delivery is tried again and succeeds, once.
    to.primary = first;
    deliver(&vault, &to).unwrap();
    deliver(&vault, &to).unwrap();
    let body = first_rx.recv().unwrap();
    assert!(body.contains(&id) && body.contains("ward-a"));
    assert!(!body.contains("0123456789abcdef") && !body.contains("SYNTHETIC"));
    assert!(first_rx.try_recv().is_err());

    to.ack_within = Duration::ZERO;
    deliver(&vault, &to).unwrap();
    assert!(second_rx.recv().unwrap().contains("\"second\""));

    let key = SigningKey::from_bytes(&[1; 32]);
    vault
        .register_key("staff", "nurse-1", &hex::encode(key.verifying_key()))
        .unwrap();
    let sig = key.sign(&staff_digest("ack", &id, "nurse-1", "review"));
    vault
        .acknowledge(&id, "review", "nurse-1", &sig.to_bytes())
        .unwrap();
    assert!(vault.unacknowledged().unwrap().is_empty());
}
