//! Policy delivery through the gateway: the node verifies what it is handed.
mod common;

use common::*;
use ed25519_dalek::SigningKey;
use uncle_node::{
    fetch,
    policy::{self, Policy},
};

#[tokio::test]
async fn a_node_pulls_verifies_and_reports_its_policy() {
    let stack = start().await;
    let published = stack.dir.path().join("policies");
    std::fs::create_dir(&published).unwrap();
    let (l, url) = listener().await;
    let gateway = uncle_gateway::Gateway::default().policies(published.clone());
    tokio::spawn(async move { gateway.serve(l, uncle_gateway::Role::Node, None).await });

    let v = stack.vault.clone();
    let key = SigningKey::from_bytes(&[8; 32]);
    v.register_key(
        "management",
        "management",
        &hex::encode(key.verifying_key()),
    )
    .unwrap();
    let publish = |version, hotline: &str, signer: &SigningKey| {
        let signed = policy::sign(
            Policy {
                version,
                node_id: "ward-a".into(),
                hotline: hotline.into(),
                emotion_intensity_stop: 6,
                agents_enabled: true,
                model: None,
            },
            signer,
        )
        .unwrap();
        std::fs::write(
            published.join("ward-a.json"),
            serde_json::to_vec(&signed).unwrap(),
        )
        .unwrap();
    };
    let applied = || std::fs::read_to_string(published.join("ward-a.applied")).unwrap();

    // Nothing published yet.
    fetch::once(&url, &v, None, 8).await.unwrap();
    assert!(v.policy().is_none());

    publish(3, "988", &key);
    fetch::once(&url, &v, None, 8).await.unwrap();
    assert_eq!(v.policy().unwrap().hotline, "988");
    for _ in 0..50 {
        if applied() == "3" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(applied(), "3");

    // A gateway that offers a forged or an older file changes nothing.
    publish(4, "111", &SigningKey::from_bytes(&[9; 32]));
    assert!(fetch::once(&url, &v, None, 8).await.is_err());
    publish(2, "111", &key);
    fetch::once(&url, &v, None, 8).await.unwrap();
    assert_eq!(v.policy().unwrap().version, 3);
}
