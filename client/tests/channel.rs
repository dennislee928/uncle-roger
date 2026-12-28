//! Phase 1: the encrypted path and node authentication.
mod common;

use common::*;
use ed25519_dalek::SigningKey;
use futures_util::{SinkExt, StreamExt};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio_tungstenite::{accept_async, connect_async, tungstenite::Message};
use uncle_client::Client;

const MARKER: &str = "SYNTHETIC-MARKER-7f3a91";

#[tokio::test]
async fn wrong_pinned_key_and_unknown_node_are_refused() {
    let stack = start().await;
    let other = SigningKey::from_bytes(&[2; 32]).verifying_key();
    let err = Client::connect(&stack.url, "ward-a", &other, None)
        .await
        .err()
        .unwrap();
    assert!(err.to_string().contains("authentication failed"), "{err}");
    let real = stack.vault.identity.verifying_key();
    assert!(Client::connect(&stack.url, "ward-z", &real, None)
        .await
        .is_err());
}

/// Every frame the relay handles is 4096 bytes and contains no plaintext.
#[tokio::test]
async fn wire_carries_only_fixed_size_ciphertext() {
    let stack = start().await;
    let (l, tap_url) = listener().await;
    let seen = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
    let log = seen.clone();
    let upstream = stack.url.clone();
    tokio::spawn(async move {
        let (s, _) = l.accept().await.unwrap();
        let down = accept_async(s).await.unwrap();
        let (up, _) = connect_async(format!("{upstream}/v1/patient/ward-a"))
            .await
            .unwrap();
        let ((mut dw, mut dr), (mut uw, mut ur)) = (down.split(), up.split());
        loop {
            tokio::select! {
                Some(Ok(m)) = dr.next() => {
                    if let Message::Binary(b) = &m { log.lock().unwrap().push(b.to_vec()); }
                    if uw.send(m).await.is_err() { break }
                }
                Some(Ok(m)) = ur.next() => {
                    if let Message::Binary(b) = &m { log.lock().unwrap().push(b.to_vec()); }
                    if dw.send(m).await.is_err() { break }
                }
                else => break,
            }
        }
    });
    let key = stack.vault.identity.verifying_key();
    let mut c = Client::connect(&tap_url, "ward-a", &key, None)
        .await
        .unwrap();
    let code = c.register(PASS, LAST3, CONTACT).await.unwrap();
    c.login(&code, PASS, LAST3).await.unwrap();
    c.say(MARKER).await.unwrap();
    let frames = seen.lock().unwrap();
    assert!(frames.len() >= 14, "{}", frames.len());
    for f in frames.iter() {
        assert_eq!(f.len(), 4096);
        for secret in [MARKER, PASS, CONTACT, code.as_str()] {
            assert!(!contains(f, secret));
        }
    }
}

#[tokio::test]
async fn relay_drops_malformed_and_oversized_frames() {
    let stack = start().await;
    for bad in [vec![0u8; 100], vec![0u8; 4096], vec![0u8; 8192]] {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let (mut ws, _) = connect_async(format!("{}/v1/patient/ward-a", stack.url))
            .await
            .unwrap();
        ws.next().await.unwrap().unwrap(); // paired
        let _ = ws.send(Message::Binary(bad.into())).await;
        let closed = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                match ws.next().await {
                    None | Some(Err(_)) | Some(Ok(Message::Close(_))) => break,
                    _ => {}
                }
            }
        });
        closed.await.expect("relay keeps a bad connection open");
    }
}
