//! Outbound connection to the relay and the encrypted request loop.

use crate::app::{App, Session};
use ed25519_dalek::SigningKey;
use futures_util::{SinkExt, StreamExt};
use std::{sync::Arc, time::Duration};
use tokio::{net::TcpStream, sync::mpsc};
use tokio_rustls::rustls::ClientConfig;
use tokio_tungstenite::{
    connect_async_tls_with_config, tungstenite::Message, Connector, MaybeTlsStream, WebSocketStream,
};
use uncle_contracts::{
    app::{Request, Response, EXT_APP},
    from_frame, node_path, sign_node_auth,
    snow_crypto::{ChatSession, Handshaker, Step},
    snow_proto::{ClientMsg, Handshake, Inner, PeerEnvelope, Role, ServerMsg},
    to_frame, HandshakeTranscript, EXT_NODE_AUTH,
};

/// A patient must finish the handshake within this time once paired.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(20);

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// Keep one socket waiting at the relay; serve each pairing in its own task.
pub async fn run(relay: &str, app: Arc<App>, tls: Option<Arc<ClientConfig>>) -> anyhow::Result<()> {
    let url = format!(
        "{}{}",
        relay.trim_end_matches('/'),
        node_path(&app.vault.node_id)
    );
    let (paired_tx, mut paired_rx) = mpsc::channel::<()>(1);
    loop {
        let (app, url, tls, paired) = (app.clone(), url.clone(), tls.clone(), paired_tx.clone());
        tokio::spawn(async move {
            if waiting(&url, app, tls, paired.clone()).await.is_err() {
                eprintln!("session_error");
                // Back off so an unreachable relay doesn't cause a busy loop.
                tokio::time::sleep(Duration::from_secs(1)).await;
                let _ = paired.try_send(());
            }
        });
        // Refill when the waiting socket gets a patient (or fails).
        paired_rx.recv().await;
    }
}

async fn waiting(
    url: &str,
    app: Arc<App>,
    tls: Option<Arc<ClientConfig>>,
    paired: mpsc::Sender<()>,
) -> anyhow::Result<()> {
    let connector = tls.map(Connector::Rustls);
    let (mut ws, _) = connect_async_tls_with_config(url, None, false, connector).await?;
    match recv(&mut ws).await? {
        Some(ServerMsg::PeerJoined) => {}
        _ => anyhow::bail!("expected pairing"),
    }
    let _ = paired.send(()).await;
    // The socket is used up: errors from here on must not refill the slot twice.
    if serve_patient(&mut ws, app).await.is_err() {
        eprintln!("patient_session_error");
    }
    Ok(())
}

async fn serve_patient(ws: &mut Ws, app: Arc<App>) -> anyhow::Result<()> {
    let mut chat = tokio::time::timeout(
        HANDSHAKE_TIMEOUT,
        handshake(ws, &app.vault.node_id, &app.vault.identity),
    )
    .await??;
    let mut session = Session::default();
    let result = requests(ws, &mut chat, &app, &mut session).await;
    // Leaving with a safety question open counts as no answer.
    app.abandon(&mut session);
    result
}

async fn requests(
    ws: &mut Ws,
    chat: &mut ChatSession,
    app: &Arc<App>,
    session: &mut Session,
) -> anyhow::Result<()> {
    let mut deadline = None;
    let mut open_question = None;
    loop {
        let msg = match deadline {
            None => recv(ws).await?,
            Some(at) => match tokio::time::timeout_at(at, recv(ws)).await {
                Ok(m) => m?,
                Err(_) => {
                    app.abandon(session);
                    deadline = None;
                    open_question = None;
                    continue;
                }
            },
        };
        let Some(ServerMsg::Relay(bytes)) = msg else {
            return Ok(());
        };
        let env: PeerEnvelope = postcard::from_bytes(&bytes)?;
        // A replayed or tampered ciphertext is dropped, not answered.
        let Ok(Inner::Ext {
            kind: EXT_APP,
            data,
        }) = chat.decrypt(&env)
        else {
            continue;
        };
        let request: Request = postcard::from_bytes(&data)?;
        // Argon2, file IO and model calls block.
        let (worker, mut taken) = (app.clone(), std::mem::take(session));
        let (response, back) = tokio::task::spawn_blocking(move || {
            let r = worker.handle(&mut taken, request);
            (r, taken)
        })
        .await?;
        *session = back;
        // Other requests must not push the answer window further away.
        let question = session.question();
        if question != open_question {
            open_question = question;
            deadline = app
                .awaiting_answer(session)
                .map(|d| tokio::time::Instant::now() + d);
        }
        let encrypted = encode(chat, &response)
            .or_else(|_| encode(chat, &Response::Error("reply too large".into())))?;
        relay(ws, &encrypted).await?;
    }
}

fn encode(chat: &mut ChatSession, r: &Response) -> anyhow::Result<PeerEnvelope> {
    Ok(chat.encrypt(&Inner::Ext {
        kind: EXT_APP,
        data: postcard::to_allocvec(r)?,
    })?)
}

async fn handshake(ws: &mut Ws, node_id: &str, key: &SigningKey) -> anyhow::Result<ChatSession> {
    let (mut hs, commit) = Handshaker::new(Role::Responder);
    relay(ws, &PeerEnvelope::Handshake(commit.clone())).await?;
    let mut theirs: Vec<Handshake> = Vec::new();
    let mut reveal = None;
    loop {
        let Some(ServerMsg::Relay(bytes)) = recv(ws).await? else {
            anyhow::bail!("peer left during handshake");
        };
        match postcard::from_bytes(&bytes)? {
            PeerEnvelope::Handshake(m) => {
                anyhow::ensure!(theirs.len() < 2, "extra handshake message");
                theirs.push(m.clone());
                match hs.on_message(m)? {
                    Step::Send(r) => {
                        reveal = Some(r.clone());
                        relay(ws, &PeerEnvelope::Handshake(r)).await?;
                    }
                    Step::AwaitPreKey => {}
                    Step::Established { .. } => anyhow::bail!("wrong role"),
                }
            }
            first @ PeerEnvelope::Olm { .. } => {
                let (mut chat, _) = hs.accept(&first)?;
                let [patient_commit, patient_reveal] = theirs.as_slice() else {
                    anyhow::bail!("incomplete handshake");
                };
                let digest = HandshakeTranscript {
                    patient_commit,
                    node_commit: &commit,
                    patient_reveal,
                    node_reveal: reveal
                        .as_ref()
                        .ok_or_else(|| anyhow::anyhow!("no reveal"))?,
                }
                .digest(node_id);
                let auth = chat.encrypt(&Inner::Ext {
                    kind: EXT_NODE_AUTH,
                    data: sign_node_auth(key, &digest),
                })?;
                relay(ws, &auth).await?;
                return Ok(chat);
            }
        }
    }
}

async fn relay(ws: &mut Ws, env: &PeerEnvelope) -> anyhow::Result<()> {
    let msg = ClientMsg::Relay(postcard::to_allocvec(env)?);
    ws.send(Message::Binary(to_frame(&msg)?.into())).await?;
    Ok(())
}

async fn recv(ws: &mut Ws) -> anyhow::Result<Option<ServerMsg>> {
    while let Some(m) = ws.next().await {
        match m? {
            Message::Binary(b) => return Ok(Some(from_frame(&b)?)),
            Message::Close(_) => break,
            _ => {}
        }
    }
    Ok(None)
}
