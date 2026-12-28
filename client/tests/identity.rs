//! Phase 3: passphrase, pseudonym and file key.
mod common;

use common::*;
use uncle_contracts::app::{Request, Response};

#[tokio::test]
async fn register_login_and_nothing_secret_is_stored() {
    let stack = start().await;
    let (mut c, code) = stack.patient().await;
    c.say("我今天覺得很累").await.unwrap();
    let stored = stack.stored();
    for secret in [PASS, CONTACT, "0900-000-678", "很累"] {
        assert!(!contains(&stored, secret), "{secret}");
    }
    assert_eq!(code.len(), 16);
    // Without the file key the node cannot open the profile.
    assert!(stack.vault.load_profile(&code, &[0; 32]).is_err());
}

#[tokio::test]
async fn weak_secrets_are_refused_on_the_device() {
    let stack = start().await;
    let mut c = stack.connect().await;
    assert!(c.register("short", LAST3, CONTACT).await.is_err());
    assert!(c.register("aaaaaaaaaa", LAST3, CONTACT).await.is_err());
    assert!(c.register(PASS, "12a", CONTACT).await.is_err());
    assert!(c.register(PASS, LAST3, " ").await.is_err());
}

#[tokio::test]
async fn wrong_passphrase_fails_and_guessing_locks_the_code() {
    let stack = start().await;
    let (c, code) = stack.patient().await;
    c.close().await;
    for _ in 0..5 {
        let mut guess = stack.connect().await;
        assert!(guess
            .login(&code, "not-the-passphrase", LAST3)
            .await
            .is_err());
    }
    let mut right = stack.connect().await;
    assert!(
        right.login(&code, PASS, LAST3).await.is_err(),
        "locked after five failures"
    );
    let mut unknown = stack.connect().await;
    assert!(unknown
        .login("0123456789abcdef", PASS, LAST3)
        .await
        .is_err());
}

#[tokio::test]
async fn deactivation_removes_the_data() {
    let stack = start().await;
    let (mut c, code) = stack.patient().await;
    assert!(matches!(
        c.request(&Request::Deactivate).await.unwrap(),
        Response::Done
    ));
    assert!(stack.vault.account(&code).is_none());
    let mut again = stack.connect().await;
    assert!(again.login(&code, PASS, LAST3).await.is_err());
}

#[tokio::test]
async fn requests_need_a_login() {
    let stack = start().await;
    let mut c = stack.connect().await;
    assert!(c.say("hi").await.is_err());
    assert!(matches!(
        c.request(&Request::Habits).await.unwrap(),
        Response::Error(_)
    ));
}
