//! Delivers alerts to webhooks on the ward intranet. Only ids leave the node. A
//! failed delivery is retried; an alert nobody acknowledges in time also goes
//! to the second contact.

use crate::vault::{now, Vault};
use std::{sync::Arc, time::Duration};

#[derive(Debug, Clone)]
pub struct Notify {
    pub primary: String,
    pub second: Option<String>,
    pub ack_within: Duration,
}

fn post(url: &str, body: &serde_json::Value) -> bool {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(5)))
        .proxy(None)
        .max_redirects(0)
        .build()
        .into();
    agent.post(url).send_json(body).is_ok()
}

/// One pass over everything not yet acknowledged.
pub fn deliver(vault: &Vault, to: &Notify) -> anyhow::Result<()> {
    for alert in vault.unacknowledged()? {
        let age = now().saturating_sub(vault.alerted_at(&alert.id, &alert.kind).unwrap_or(0));
        let second = to
            .second
            .as_ref()
            .filter(|_| age >= to.ack_within.as_secs());
        for (level, url) in [("primary", Some(&to.primary)), ("second", second)] {
            let Some(url) = url else { continue };
            let key = format!("{} {} {level}", alert.id, alert.kind);
            if vault.was_notified(&key) {
                continue;
            }
            let body = serde_json::json!({
                "node_id": vault.node_id,
                "event_id": alert.id,
                "kind": alert.kind,
                "level": level,
            });
            if post(url, &body) {
                vault.audit("notified", &key)?;
            } else {
                eprintln!("notify_failed {level}");
            }
        }
    }
    Ok(())
}

pub async fn run(vault: Arc<Vault>, to: Notify, every: Duration) {
    loop {
        let (v, t) = (vault.clone(), to.clone());
        let done = tokio::task::spawn_blocking(move || deliver(&v, &t)).await;
        if !matches!(done, Ok(Ok(()))) {
            eprintln!("notify_error");
        }
        tokio::time::sleep(every).await;
    }
}
