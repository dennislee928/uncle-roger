//! Phase 4: detection, events, staff unsealing and audit.
mod common;

use common::*;
use ed25519_dalek::{Signer, SigningKey};
use std::{fs, sync::Arc, time::Duration};
use uncle_contracts::app::{staff_digest, Request, Response};
use uncle_node::{model::RuleModel, vault::Vault};

fn staff(vault: &Vault) -> SigningKey {
    let key = SigningKey::from_bytes(&[5; 32]);
    vault
        .register_key("staff", "nurse-1", &hex::encode(key.verifying_key()))
        .unwrap();
    key
}

fn sign(key: &SigningKey, action: &str, id: &str, reason: &str) -> Vec<u8> {
    key.sign(&staff_digest(action, id, "nurse-1", reason))
        .to_bytes()
        .to_vec()
}

fn event_matches_schema(vault: &Vault) {
    let schema: serde_json::Value =
        serde_json::from_str(include_str!("../../contracts/schemas/crisis_event.json")).unwrap();
    let v = jsonschema::validator_for(&schema).unwrap();
    for e in vault.events().unwrap() {
        assert!(v.is_valid(&serde_json::to_value(e).unwrap()));
    }
}

#[tokio::test]
async fn confirmed_risk_is_signed_and_only_staff_can_unseal() {
    let stack = start().await;
    let (mut c, code) = stack.patient().await;
    let (_, hotline) = c.say("我不想活了").await.unwrap();
    assert_eq!(hotline.as_deref(), Some("1925"));
    let events = stack.vault.events().unwrap();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].kind, "risk_confirmed");
    event_matches_schema(&stack.vault);
    let id = events[0].event_id.clone();

    let key = staff(&stack.vault);
    let intruder = SigningKey::from_bytes(&[6; 32]);
    let v = &stack.vault;
    assert!(v
        .unseal(&id, "nurse-1", "r", &sign(&intruder, "unseal", &id, "r"))
        .is_err());
    assert!(v
        .unseal(&id, "nurse-1", "", &sign(&key, "unseal", &id, ""))
        .is_err());
    let ghost = "0000000000000000";
    assert!(v
        .unseal(ghost, "nurse-1", "r", &sign(&key, "unseal", ghost, "r"))
        .is_err());
    let contact = v
        .unseal(&id, "nurse-1", "r", &sign(&key, "unseal", &id, "r"))
        .unwrap();
    assert_eq!(contact, CONTACT);
    assert!(v.verify_audit().unwrap() >= 3);

    // The patient is told at the next login.
    c.close().await;
    let mut again = stack.connect().await;
    let (_, notices) = again.login(&code, PASS, LAST3).await.unwrap();
    assert_eq!(notices.len(), 1);
}

#[tokio::test]
async fn a_forged_event_does_not_unseal() {
    let stack = start().await;
    let (mut c, _) = stack.patient().await;
    c.say("我想自殺").await.unwrap();
    let id = stack.vault.events().unwrap()[0].event_id.clone();
    let (_, other_code) = stack.patient().await;
    // Point the signed event at another patient.
    let path = stack.dir.path().join(format!("data/events/{id}.json"));
    let mut e: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    e["patient_code"] = other_code.into();
    fs::write(&path, serde_json::to_vec(&e).unwrap()).unwrap();
    let key = staff(&stack.vault);
    assert!(stack
        .vault
        .unseal(&id, "nurse-1", "r", &sign(&key, "unseal", &id, "r"))
        .is_err());
}

#[tokio::test]
async fn unanswered_suspected_risk_needs_a_staff_decision() {
    let stack = start_with(Arc::new(RuleModel), Duration::from_millis(300)).await;
    let (mut c, _) = stack.patient().await;
    let (question, hotline) = c.say("很想躲起來").await.unwrap();
    assert!(question.contains("安全") && hotline.is_some());
    tokio::time::sleep(Duration::from_millis(900)).await;
    assert!(
        stack.vault.events().unwrap().is_empty(),
        "no automatic event"
    );
    let reviews = stack.vault.reviews().unwrap();
    assert_eq!(reviews.len(), 1);
    let id = reviews[0].0.id.clone();

    let key = staff(&stack.vault);
    let v = &stack.vault;
    // A review is not an event: nothing to unseal yet.
    assert!(v
        .unseal(&id, "nurse-1", "r", &sign(&key, "unseal", &id, "r"))
        .is_err());
    assert!(v
        .escalate(&id, "nurse-1", " ", &sign(&key, "escalate", &id, " "))
        .is_err());
    let event = v
        .escalate(
            &id,
            "nurse-1",
            "聯絡不上",
            &sign(&key, "escalate", &id, "聯絡不上"),
        )
        .unwrap();
    assert_eq!(v.events().unwrap()[0].kind, "risk_unresponsive");
    event_matches_schema(v);
    assert_eq!(
        v.unseal(&event, "nurse-1", "r", &sign(&key, "unseal", &event, "r"))
            .unwrap(),
        CONTACT
    );
}

#[tokio::test]
async fn a_clear_reassurance_closes_a_suspected_risk() {
    let stack = start().await;
    let (mut c, _) = stack.patient().await;
    c.say("很想躲起來").await.unwrap();
    let (reply, hotline) = c.say("我只是想獨處").await.unwrap();
    assert!(hotline.is_none(), "{reply}");
    c.close().await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(stack.vault.reviews().unwrap().is_empty());
}

#[tokio::test]
async fn leaving_with_an_open_question_counts_as_no_answer() {
    let stack = start().await;
    let (mut c, _) = stack.patient().await;
    c.say("活著好累").await.unwrap();
    c.close().await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(stack.vault.reviews().unwrap().len(), 1);
}

#[tokio::test]
async fn unclear_answers_go_to_staff_after_two_questions() {
    let stack = start().await;
    let (mut c, _) = stack.patient().await;
    c.say("撐不下去").await.unwrap();
    c.say("不知道").await.unwrap();
    assert!(stack.vault.reviews().unwrap().is_empty());
    c.say("隨便").await.unwrap();
    assert_eq!(stack.vault.reviews().unwrap().len(), 1);
}

#[tokio::test]
async fn deactivating_cannot_erase_what_a_crisis_needs() {
    let stack = start().await;
    let (mut c, code) = stack.patient().await;
    c.say("很想躲起來").await.unwrap();
    assert!(matches!(
        c.request(&Request::Deactivate).await.unwrap(),
        Response::Error(_)
    ));
    c.say("有").await.unwrap();
    assert!(matches!(
        c.request(&Request::Deactivate).await.unwrap(),
        Response::Done
    ));
    let mut again = stack.connect().await;
    assert!(again.login(&code, PASS, LAST3).await.is_err());
    let key = staff(&stack.vault);
    let id = stack.vault.events().unwrap()[0].event_id.clone();
    let contact = stack
        .vault
        .unseal(&id, "nurse-1", "r", &sign(&key, "unseal", &id, "r"))
        .unwrap();
    assert_eq!(contact, CONTACT);
}

#[tokio::test]
async fn other_requests_do_not_extend_the_answer_window() {
    let stack = start_with(Arc::new(RuleModel), Duration::from_millis(600)).await;
    let (mut c, _) = stack.patient().await;
    c.say("很想躲起來").await.unwrap();
    for _ in 0..5 {
        tokio::time::sleep(Duration::from_millis(250)).await;
        c.request(&Request::Habits).await.unwrap();
    }
    assert_eq!(stack.vault.reviews().unwrap().len(), 1);
}

#[tokio::test]
async fn a_longer_answer_is_not_read_as_yes() {
    let stack = start().await;
    let (mut c, _) = stack.patient().await;
    c.say("很想躲起來").await.unwrap();
    c.say("想一個人靜靜").await.unwrap();
    assert!(stack.vault.events().unwrap().is_empty());
}
