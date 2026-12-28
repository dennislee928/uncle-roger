//! Staff interface inside the ward network. Mutual TLS admits a staff machine;
//! each action also needs the staff member's own signature.

use crate::vault::{random_id, Vault};
use ed25519_dalek::Signature;
use std::{sync::Arc, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
};
use tokio_rustls::{rustls::ServerConfig, TlsAcceptor};
use uncle_contracts::admin::{session_digest, Act, Hello, Item, Reply, Request, MAX_LINE};

const TIMEOUT: Duration = Duration::from_secs(10);

pub async fn serve(listener: TcpListener, vault: Arc<Vault>, tls: Arc<ServerConfig>) {
    let tls = TlsAcceptor::from(tls);
    loop {
        let Ok((stream, _)) = listener.accept().await else {
            tokio::time::sleep(Duration::from_secs(1)).await;
            continue;
        };
        let (vault, tls) = (vault.clone(), tls.clone());
        tokio::spawn(async move {
            let done = tokio::time::timeout(TIMEOUT, connection(stream, vault, tls)).await;
            if !matches!(done, Ok(Ok(()))) {
                eprintln!("admin_error");
            }
        });
    }
}

async fn connection(stream: TcpStream, vault: Arc<Vault>, tls: TlsAcceptor) -> anyhow::Result<()> {
    let mut stream = BufReader::new(tls.accept(stream).await?);
    let hello = Hello {
        node_id: vault.node_id.clone(),
        nonce: random_id(),
    };
    send(&mut stream, &hello).await?;
    let mut line = String::new();
    (&mut stream)
        .take(MAX_LINE as u64)
        .read_line(&mut line)
        .await?;
    let request: Request = serde_json::from_str(&line)?;
    let nonce = hello.nonce;
    let reply = tokio::task::spawn_blocking(move || {
        handle(&vault, &nonce, request).unwrap_or_else(|e| Reply::Error(e.to_string()))
    })
    .await?;
    send(&mut stream, &reply).await?;
    stream.shutdown().await?;
    Ok(())
}

async fn send<T: serde::Serialize>(
    stream: &mut BufReader<tokio_rustls::server::TlsStream<TcpStream>>,
    value: &T,
) -> anyhow::Result<()> {
    let mut line = serde_json::to_vec(value)?;
    line.push(b'\n');
    stream.write_all(&line).await?;
    stream.flush().await?;
    Ok(())
}

fn handle(vault: &Vault, nonce: &str, request: Request) -> anyhow::Result<Reply> {
    Ok(match request {
        Request::List => Reply::Lists {
            unacknowledged: vault.unacknowledged()?,
            reviews: vault
                .reviews()?
                .into_iter()
                .map(|(r, summary)| Item {
                    kind: "review".into(),
                    id: r.id,
                    patient_code: r.patient_code,
                    occurred_at: r.occurred_at,
                    summary,
                })
                .collect(),
            events: vault
                .events()?
                .into_iter()
                .map(|e| {
                    let summary = vault.summary(&e.event_id, &hex::decode(&e.summary)?)?;
                    Ok(Item {
                        kind: e.kind,
                        id: e.event_id,
                        patient_code: e.patient_code,
                        occurred_at: e.occurred_at,
                        summary,
                    })
                })
                .collect::<anyhow::Result<_>>()?,
            followups: vault.pending_followups(),
        },
        Request::Do {
            act,
            id,
            staff,
            note,
            signature,
            session,
        } => {
            let session = Signature::from_slice(&hex::decode(session)?)?;
            vault.check_staff(
                &staff,
                &session_digest(nonce, act, &id, &staff),
                &session.to_bytes(),
            )?;
            let sig = hex::decode(signature)?;
            Reply::Done(match act {
                Act::Ack => {
                    vault.acknowledge(&id, &note, &staff, &sig)?;
                    "已確認".into()
                }
                Act::Escalate => {
                    let event = vault.escalate(&id, &staff, &note, &sig)?;
                    format!("已升級為事件 {event}")
                }
                Act::Unseal => format!("聯絡方式：{}", vault.unseal(&id, &staff, &note, &sig)?),
                Act::Followup => {
                    vault.follow_up(&id, &staff, &note, &sig)?;
                    "已記錄覆核".into()
                }
            })
        }
    })
}
