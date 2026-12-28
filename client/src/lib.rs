//! Patient end of the E2EE session. Nothing is sent until the node has proved
//! it holds the pinned identity key. The passphrase never leaves this process.
#![forbid(unsafe_code)]

use crypto_box::PublicKey;
use ed25519_dalek::VerifyingKey;
use futures_util::{SinkExt, StreamExt};
use rand::{rngs::OsRng, RngCore};
use std::{sync::Arc, time::Duration};
use tokio::net::TcpStream;
use tokio_rustls::rustls::ClientConfig;
use tokio_tungstenite::{
    connect_async_tls_with_config, tungstenite::Message, Connector, MaybeTlsStream, WebSocketStream,
};
use uncle_contracts::{
    app::{Request, Response, CONTRACT_VERSION, EXT_APP},
    from_frame,
    pake::{
        self,
        opaque_ke::{
            ClientLogin, ClientLoginFinishParameters, ClientRegistration,
            ClientRegistrationFinishParameters, CredentialResponse, RegistrationResponse,
        },
        Suite,
    },
    patient_path,
    snow_crypto::{ChatSession, Handshaker, Step},
    snow_proto::{ClientMsg, Handshake, Inner, PeerEnvelope, Role, ServerMsg},
    to_frame, verify_node_auth, HandshakeTranscript, EXT_NODE_AUTH,
};
use zeroize::Zeroizing;

const TIMEOUT: Duration = Duration::from_secs(60);
const KEY_AAD: &[u8] = b"uncle-roger/file-key/v1";

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

pub struct Client {
    ws: Ws,
    chat: ChatSession,
}

pub fn parse_node_key(hex_key: &str) -> anyhow::Result<VerifyingKey> {
    let mut b = [0u8; 32];
    hex::decode_to_slice(hex_key.trim(), &mut b)?;
    Ok(VerifyingKey::from_bytes(&b)?)
}

fn opaque<T, E>(r: Result<T, E>) -> anyhow::Result<T> {
    r.map_err(|_| anyhow::anyhow!("authentication protocol failed"))
}

fn unexpected(r: Response) -> anyhow::Error {
    match r {
        Response::Error(e) => anyhow::anyhow!("node refused: {e}"),
        _ => anyhow::anyhow!("unexpected response"),
    }
}

fn export_key(export: &[u8]) -> Zeroizing<[u8; 32]> {
    let mut k = Zeroizing::new([0u8; 32]);
    k.copy_from_slice(&export[..32]);
    k
}

impl Client {
    pub async fn connect(
        relay: &str,
        node_id: &str,
        node_key: &VerifyingKey,
        tls: Option<Arc<ClientConfig>>,
    ) -> anyhow::Result<Self> {
        anyhow::ensure!(uncle_contracts::valid_node_id(node_id), "invalid node id");
        let url = format!("{}{}", relay.trim_end_matches('/'), patient_path(node_id));
        tokio::time::timeout(TIMEOUT, Self::open(&url, node_id, node_key, tls)).await?
    }

    async fn open(
        url: &str,
        node_id: &str,
        node_key: &VerifyingKey,
        tls: Option<Arc<ClientConfig>>,
    ) -> anyhow::Result<Self> {
        let connector = tls.map(Connector::Rustls);
        let (mut ws, _) = connect_async_tls_with_config(url, None, false, connector).await?;
        match recv(&mut ws).await? {
            ServerMsg::PeerJoined => {}
            _ => anyhow::bail!("node is not available"),
        }
        let (mut hs, commit) = Handshaker::new(Role::Initiator);
        send(&mut ws, &PeerEnvelope::Handshake(commit.clone())).await?;
        let mut theirs: Vec<Handshake> = Vec::new();
        let mut reveal = None;
        let mut chat = loop {
            let PeerEnvelope::Handshake(m) = recv_env(&mut ws).await? else {
                anyhow::bail!("unexpected message during handshake");
            };
            theirs.push(m.clone());
            match hs.on_message(m)? {
                Step::Send(r) => {
                    reveal = Some(r.clone());
                    send(&mut ws, &PeerEnvelope::Handshake(r)).await?;
                }
                Step::Established { session, first } => {
                    send(&mut ws, &first).await?;
                    break *session;
                }
                Step::AwaitPreKey => anyhow::bail!("wrong role"),
            }
        };
        let [node_commit, node_reveal] = theirs.as_slice() else {
            anyhow::bail!("incomplete handshake");
        };
        let digest = HandshakeTranscript {
            patient_commit: &commit,
            node_commit,
            patient_reveal: reveal
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("no reveal"))?,
            node_reveal,
        }
        .digest(node_id);
        let env = recv_env(&mut ws).await?;
        match chat.decrypt(&env)? {
            Inner::Ext {
                kind: EXT_NODE_AUTH,
                data,
            } if verify_node_auth(node_key, &digest, &data) => {}
            _ => anyhow::bail!("node authentication failed; nothing was sent"),
        }
        Ok(Self { ws, chat })
    }

    pub async fn request(&mut self, request: &Request) -> anyhow::Result<Response> {
        let env = self.chat.encrypt(&Inner::Ext {
            kind: EXT_APP,
            data: postcard::to_allocvec(request)?,
        })?;
        send(&mut self.ws, &env).await?;
        tokio::time::timeout(TIMEOUT, async {
            loop {
                let env = recv_env(&mut self.ws).await?;
                if let Inner::Ext {
                    kind: EXT_APP,
                    data,
                } = self.chat.decrypt(&env)?
                {
                    return Ok(postcard::from_bytes(&data)?);
                }
            }
        })
        .await?
    }

    /// Returns the random patient code. The caller must have shown the service
    /// agreement and received consent. There is no passphrase reset.
    pub async fn register(
        &mut self,
        passphrase: &str,
        last3: &str,
        contact: &str,
    ) -> anyhow::Result<String> {
        let secret = pake::patient_secret(passphrase, last3).map_err(|e| anyhow::anyhow!(e))?;
        anyhow::ensure!(
            !contact.trim().is_empty() && contact.len() <= 200,
            "contact details required"
        );
        let start = opaque(ClientRegistration::<Suite>::start(&mut OsRng, &secret))?;
        let (code, message, escrow) = match self
            .request(&Request::RegisterStart {
                message: start.message.serialize().to_vec(),
            })
            .await?
        {
            Response::RegisterStarted {
                code,
                message,
                escrow_public,
            } => (code, message, escrow_public),
            other => return Err(unexpected(other)),
        };
        let done = opaque(start.state.finish(
            &mut OsRng,
            &secret,
            opaque(RegistrationResponse::deserialize(&message))?,
            ClientRegistrationFinishParameters::default(),
        ))?;
        let mut file_key = Zeroizing::new([0u8; 32]);
        OsRng.fill_bytes(file_key.as_mut());
        let wrapped_key = pake::seal(&export_key(&done.export_key), KEY_AAD, file_key.as_ref());
        let sealed_contact = PublicKey::from(escrow)
            .seal(&mut OsRng, contact.as_bytes())
            .map_err(|_| anyhow::anyhow!("cannot seal contact details"))?;
        match self
            .request(&Request::RegisterFinish {
                upload: done.message.serialize().to_vec(),
                wrapped_key,
                file_key: *file_key,
                contract_version: CONTRACT_VERSION.into(),
                sealed_contact,
            })
            .await?
        {
            Response::Done => Ok(code),
            other => Err(unexpected(other)),
        }
    }

    /// Returns the greeting and any notices (for example that contact details
    /// were unsealed).
    pub async fn login(
        &mut self,
        code: &str,
        passphrase: &str,
        last3: &str,
    ) -> anyhow::Result<(String, Vec<String>)> {
        let secret = pake::patient_secret(passphrase, last3).map_err(|e| anyhow::anyhow!(e))?;
        let start = opaque(ClientLogin::<Suite>::start(&mut OsRng, &secret))?;
        let (message, wrapped) = match self
            .request(&Request::LoginStart {
                code: code.into(),
                message: start.message.serialize().to_vec(),
            })
            .await?
        {
            Response::LoginChallenge {
                message,
                wrapped_key,
            } => (message, wrapped_key),
            other => return Err(unexpected(other)),
        };
        let done = start
            .state
            .finish(
                &mut OsRng,
                &secret,
                opaque(CredentialResponse::deserialize(&message))?,
                ClientLoginFinishParameters::default(),
            )
            .map_err(|_| anyhow::anyhow!("login failed"))?;
        let opened = pake::open(&export_key(&done.export_key), KEY_AAD, &wrapped)
            .ok_or_else(|| anyhow::anyhow!("login failed"))?;
        let file_key: [u8; 32] = opened[..].try_into()?;
        match self
            .request(&Request::LoginFinish {
                message: done.message.serialize().to_vec(),
                file_key,
            })
            .await?
        {
            Response::LoggedIn { greeting, notices } => Ok((greeting, notices)),
            other => Err(unexpected(other)),
        }
    }

    /// Returns the reply and, during a crisis step, the hotline to show.
    pub async fn say(&mut self, text: &str) -> anyhow::Result<(String, Option<String>)> {
        match self.request(&Request::Say { text: text.into() }).await? {
            Response::Reply { text, hotline } => Ok((text, hotline)),
            other => Err(unexpected(other)),
        }
    }

    pub async fn close(mut self) {
        let _ = self.ws.close(None).await;
    }
}

async fn send(ws: &mut Ws, env: &PeerEnvelope) -> anyhow::Result<()> {
    let msg = ClientMsg::Relay(postcard::to_allocvec(env)?);
    ws.send(Message::Binary(to_frame(&msg)?.into())).await?;
    Ok(())
}

async fn recv(ws: &mut Ws) -> anyhow::Result<ServerMsg> {
    while let Some(m) = ws.next().await {
        match m? {
            Message::Binary(b) => return Ok(from_frame(&b)?),
            Message::Close(_) => break,
            _ => {}
        }
    }
    anyhow::bail!("connection closed")
}

async fn recv_env(ws: &mut Ws) -> anyhow::Result<PeerEnvelope> {
    match recv(ws).await? {
        ServerMsg::Relay(b) => Ok(postcard::from_bytes(&b)?),
        _ => anyhow::bail!("peer is gone"),
    }
}

/// Used only to compare guessing costs.
pub fn sha256(data: &[u8]) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    Sha256::digest(data).into()
}

/// The same Argon2id settings OPAQUE runs on the device.
pub fn argon2id(data: &[u8]) -> anyhow::Result<[u8; 32]> {
    let mut out = [0u8; 32];
    argon2::Argon2::default()
        .hash_password_into(data, b"uncle-roger-bench", &mut out)
        .map_err(|_| anyhow::anyhow!("argon2 failed"))?;
    Ok(out)
}
