//! Pulls the signed policy from the gateway. The vault verifies it; the gateway
//! only learns which version this node runs.

use crate::{policy::Signed, vault::Vault};
use futures_util::{SinkExt, StreamExt};
use std::{sync::Arc, time::Duration};
use tokio_rustls::rustls::ClientConfig;
use tokio_tungstenite::{connect_async_tls_with_config, tungstenite::Message, Connector};

pub async fn once(
    relay: &str,
    vault: &Vault,
    tls: Option<Arc<ClientConfig>>,
    max_stop: u8,
) -> anyhow::Result<()> {
    let url = format!(
        "{}/v1/policy/{}",
        relay.trim_end_matches('/'),
        vault.node_id
    );
    let connector = tls.map(Connector::Rustls);
    let (mut ws, _) = connect_async_tls_with_config(url, None, false, connector).await?;
    let version = || vault.policy().map_or(0, |p| p.version);
    ws.send(Message::text(version().to_string())).await?;
    if let Some(Ok(Message::Binary(file))) = ws.next().await {
        if !file.is_empty() {
            let signed: Signed = serde_json::from_slice(&file)?;
            if signed.policy.version > version() {
                vault.apply_policy(&signed, max_stop)?;
                ws.send(Message::text(version().to_string())).await?;
            }
        }
    }
    let _ = ws.close(None).await;
    Ok(())
}

pub async fn run(
    relay: String,
    vault: Arc<Vault>,
    tls: Option<Arc<ClientConfig>>,
    max_stop: u8,
    every: Duration,
) {
    loop {
        let got = tokio::time::timeout(
            Duration::from_secs(20),
            once(&relay, &vault, tls.clone(), max_stop),
        )
        .await;
        if !matches!(got, Ok(Ok(()))) {
            eprintln!("policy_fetch_failed");
        }
        tokio::time::sleep(every).await;
    }
}
