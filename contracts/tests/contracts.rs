use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::{fs, path::PathBuf};
use uncle_contracts::{snow_proto::Handshake, *};

fn root(p: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(p)
}

fn schema(name: &str) -> jsonschema::Validator {
    let s: Value =
        serde_json::from_str(&fs::read_to_string(root("schemas").join(name)).unwrap()).unwrap();
    jsonschema::validator_for(&s).unwrap()
}

fn yaml(p: &str) -> Value {
    serde_yaml_ng::from_str(&fs::read_to_string(root(p)).unwrap()).unwrap()
}

#[test]
fn cycle_example_is_valid_and_rejects_bad_values() {
    let v = schema("cycle.json");
    let ok: Value =
        serde_json::from_str(&fs::read_to_string(root("examples/cycle.json")).unwrap()).unwrap();
    assert!(v.is_valid(&ok));
    let mut extra = ok.clone();
    extra["diagnosis"] = json!("x");
    assert!(!v.is_valid(&extra));
    let mut score = ok.clone();
    score["emotions"][0]["intensity_0_10"] = json!(11);
    assert!(!v.is_valid(&score));
    let mut status = ok;
    status["thoughts"][0]["status"] = json!("guessed");
    assert!(!v.is_valid(&status));
}

#[test]
fn activity_output_rejects_undefined_fields() {
    let v = schema("activity_output.json");
    let ok = json!({"reply":"好","activity":{"content_id":"a1","minutes":2},"profile_update":null});
    assert!(v.is_valid(&ok));
    let mut bad = ok;
    bad["tool"] = json!("shell");
    assert!(!v.is_valid(&bad));
}

#[test]
fn every_agent_spec_is_valid_and_unpublished() {
    let v = schema("agent_spec.json");
    let mut n = 0;
    for f in fs::read_dir(root("agents")).unwrap() {
        let path = f.unwrap().path();
        let mut a: Value = serde_yaml_ng::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert!(v.is_valid(&a), "{path:?}");
        assert!(a["content_reviewed_by"].is_null());
        a["signature"] = json!("signed");
        assert!(!v.is_valid(&a), "unreviewed spec must not be signable");
        n += 1;
    }
    assert_eq!(n, 6);
}

#[test]
fn crisis_events_need_their_own_evidence() {
    let v = schema("crisis_event.json");
    let base = json!({"event_id":"e","node_id":"ward-a","patient_code":"p","occurred_at":"t","summary":"s"});
    let with = |kind: &str, extra: Value| {
        let mut e = base.clone();
        e["type"] = json!(kind);
        for (k, val) in extra.as_object().unwrap() {
            e[k] = val.clone();
        }
        e
    };
    assert!(v.is_valid(&with("risk_confirmed", json!({"gateway_signature":"g"}))));
    assert!(v.is_valid(&with(
        "risk_unresponsive",
        json!({"staff_reason":"r","staff_signature":"s"})
    )));
    assert!(!v.is_valid(&with("risk_unresponsive", json!({"staff_signature":"s"}))));
    assert!(!v.is_valid(&with("risk_unresponsive", json!({"gateway_signature":"g"}))));
}

#[test]
fn dispatch_rules_are_ordered_and_enabled() {
    let d = yaml("rules/dispatch.yaml");
    let rules = d["rules"].as_array().unwrap();
    for (i, r) in rules.iter().enumerate() {
        assert_eq!(r["order"], i + 1);
        assert_eq!(r["enabled"], true);
    }
    assert_eq!(d["emotion_intensity_stop"], 8);
    assert_eq!(
        yaml("rules/questions.yaml")["types"]
            .as_array()
            .unwrap()
            .len(),
        5
    );
}

#[test]
fn node_auth_binds_transcript_and_node_id() {
    let m: Vec<Handshake> = (1..=4).map(|i| Handshake::Commit([i; 32])).collect();
    let t = HandshakeTranscript {
        patient_commit: &m[0],
        node_commit: &m[1],
        patient_reveal: &m[2],
        node_reveal: &m[3],
    };
    let key = SigningKey::from_bytes(&[7; 32]);
    let sig = sign_node_auth(&key, &t.digest("ward-a"));
    let public = key.verifying_key();
    assert!(verify_node_auth(&public, &t.digest("ward-a"), &sig));
    assert!(!verify_node_auth(&public, &t.digest("ward-b"), &sig));
    let swapped = HandshakeTranscript {
        patient_commit: &m[1],
        node_commit: &m[0],
        ..t
    };
    assert!(!verify_node_auth(&public, &swapped.digest("ward-a"), &sig));
}
