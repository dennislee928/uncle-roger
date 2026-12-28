//! Signed policy, post-unseal follow-up, summary and the temporary agent.
mod common;

use common::*;
use ed25519_dalek::{Signer, SigningKey};
use uncle_contracts::app::{staff_digest, Request, Response};
use uncle_node::policy::{self, Policy};

fn policy(version: u64, stop: u8, agents: bool) -> Policy {
    Policy {
        version,
        node_id: "ward-a".into(),
        hotline: "988".into(),
        emotion_intensity_stop: stop,
        agents_enabled: agents,
        model: None,
    }
}

#[tokio::test]
async fn only_a_signed_newer_and_stricter_policy_applies() {
    let stack = start().await;
    let management = SigningKey::from_bytes(&[8; 32]);
    let v = &stack.vault;
    let signed = |p: Policy, k: &SigningKey| policy::sign(p, k).unwrap();
    assert!(v
        .apply_policy(&signed(policy(1, 6, true), &management), 8)
        .is_err());
    v.register_key(
        "management",
        "management",
        &hex::encode(management.verifying_key()),
    )
    .unwrap();
    let forged = SigningKey::from_bytes(&[9; 32]);
    assert!(v
        .apply_policy(&signed(policy(2, 6, true), &forged), 8)
        .is_err());
    assert!(v
        .apply_policy(&signed(policy(2, 9, true), &management), 8)
        .is_err());
    let mut elsewhere = policy(2, 6, true);
    elsewhere.node_id = "ward-b".into();
    assert!(v.apply_policy(&signed(elsewhere, &management), 8).is_err());
    v.apply_policy(&signed(policy(2, 5, true), &management), 8)
        .unwrap();
    assert!(v
        .apply_policy(&signed(policy(2, 4, true), &management), 8)
        .is_err());

    // The lower threshold and the new hotline take effect.
    let (mut c, _) = stack.patient().await;
    c.say("我覺得好難過").await.unwrap();
    c.say("對").await.unwrap();
    let (reply, _) = c.say("5").await.unwrap();
    assert!(reply.contains("今天不做練習"), "{reply}");
    let (_, hotline) = c.say("我不想活了").await.unwrap();
    assert_eq!(hotline.as_deref(), Some("988"));

    v.apply_policy(&signed(policy(3, 5, false), &management), 8)
        .unwrap();
    let (reply, _) = c.say("我很累").await.unwrap();
    assert!(reply.contains("人員聯絡"), "{reply}");
}

#[tokio::test]
async fn a_release_is_followed_up_by_someone_else() {
    let stack = start().await;
    let (mut c, _) = stack.patient().await;
    c.say("我想自殺").await.unwrap();
    let v = &stack.vault;
    let id = v.events().unwrap()[0].event_id.clone();
    let keys = [
        ("nurse-1", SigningKey::from_bytes(&[1; 32])),
        ("nurse-2", SigningKey::from_bytes(&[2; 32])),
    ];
    for (name, key) in &keys {
        v.register_key("staff", name, &hex::encode(key.verifying_key()))
            .unwrap();
    }
    let sign = |i: usize, action: &str, note: &str| {
        keys[i]
            .1
            .sign(&staff_digest(action, &id, keys[i].0, note))
            .to_bytes()
    };
    assert!(v
        .follow_up(&id, "nurse-2", "n", &sign(1, "followup", "n"))
        .is_err());
    v.unseal(&id, "nurse-1", "r", &sign(0, "unseal", "r"))
        .unwrap();
    assert_eq!(v.pending_followups(), vec![id.clone()]);
    assert!(v
        .follow_up(&id, "nurse-1", "n", &sign(0, "followup", "n"))
        .is_err());
    v.follow_up(&id, "nurse-2", "n", &sign(1, "followup", "n"))
        .unwrap();
    assert!(v.pending_followups().is_empty());
    assert!(v.verify_audit().unwrap() >= 4);
}

#[tokio::test]
async fn summary_is_a_draft_and_unmatched_needs_get_a_temporary_agent() {
    let stack = start().await;
    let (mut c, _) = stack.patient().await;
    for (say, want) in [
        ("我覺得很累", "這樣對嗎"),
        ("對", "強度"),
        ("4", "想法"),
        ("我也不知道", "只記錄"),
        ("都不是", "最想讓別人知道"),
        ("希望有人聽", "存進檔案"),
        ("存", "已保存"),
    ] {
        let (reply, _) = c.say(say).await.unwrap();
        assert!(reply.contains(want), "{say} -> {reply}");
    }
    let Response::Reply { text, .. } = c.request(&Request::Summary).await.unwrap() else {
        panic!("no summary")
    };
    assert!(
        text.contains("尚未傳給任何人") && text.contains("累"),
        "{text}"
    );
    let audit = std::fs::read_to_string(stack.dir.path().join("data/audit.log")).unwrap();
    assert!(audit.contains("temporary_agent"));
}
