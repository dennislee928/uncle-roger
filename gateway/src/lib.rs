//! Outer (DMZ) gateway: a blind relay that pairs one patient socket with one
//! waiting node socket and forwards fixed-size frames. It holds no message keys
//! and never parses the peer bytes. It enforces mutual TLS, a strict upgrade
//! request, frame size and rate, and per-address connection limits.
#![forbid(unsafe_code)]

pub mod bench;
pub mod certs;
mod limits;
mod policy;

pub use limits::{Limits, Stats};

use futures_util::{SinkExt, StreamExt};
use limits::{Bucket, Guard};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::{TcpListener, TcpStream},
    sync::{mpsc, oneshot},
};
use tokio_rustls::{rustls::ServerConfig, TlsAcceptor};
use tokio_tungstenite::{
    accept_hdr_async_with_config,
    tungstenite::{
        handshake::server::{ErrorResponse, Request, Response},
        protocol::WebSocketConfig,
        Message,
    },
    WebSocketStream,
};
use uncle_contracts::{
    from_frame,
    snow_proto::{ClientMsg, ErrorCode, ServerMsg, FRAME_LEN},
    to_frame, valid_node_id,
};

const UPGRADE_TIMEOUT: Duration = Duration::from_secs(10);
const QUEUE: usize = 32;
const MAX_WAITING_PER_NODE: usize = 16;

type Outbox = mpsc::Sender<Vec<u8>>;
/// A waiting node: the sender into its socket, and where to hand it its peer.
struct Waiter {
    to_node: Outbox,
    paired: oneshot::Sender<Outbox>,
}
type Waiting = Arc<Mutex<HashMap<String, VecDeque<Waiter>>>>;

/// Which endpoints a listener exposes. In a deployment the patient listener
/// faces outwards and the node listener only faces the ward networks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Patient,
    Node,
    /// Both, for loopback development only.
    Any,
}

/// State shared by all listeners of one gateway.
#[derive(Clone, Default)]
pub struct Gateway {
    waiting: Waiting,
    guard: Arc<Guard>,
    /// SHA-256 of revoked client certificates.
    denied: Arc<HashSet<[u8; 32]>>,
    /// Signed policies to hand to nodes, if any.
    policies: Option<Arc<PathBuf>>,
}

impl Gateway {
    pub fn new(limits: Limits) -> Self {
        Self {
            waiting: Waiting::default(),
            guard: Arc::new(Guard::new(limits)),
            denied: Arc::default(),
            policies: None,
        }
    }

    /// Refuse these client certificates even though their CA still signs them.
    pub fn deny(mut self, fingerprints: impl IntoIterator<Item = [u8; 32]>) -> Self {
        self.denied = Arc::new(fingerprints.into_iter().collect());
        self
    }

    /// Serve `<dir>/<node-id>.json` to nodes and record the version each one
    /// reports in `<node-id>.applied`. The signature is checked by the node.
    pub fn policies(mut self, dir: PathBuf) -> Self {
        self.policies = Some(Arc::new(dir));
        self
    }

    pub fn stats(&self) -> Stats {
        self.guard.stats()
    }

    pub async fn serve(
        &self,
        listener: TcpListener,
        role: Role,
        tls: Option<Arc<ServerConfig>>,
    ) -> anyhow::Result<()> {
        let tls = tls.map(TlsAcceptor::from);
        loop {
            let (stream, addr) = listener.accept().await?;
            let Some(permit) = self.guard.admit(addr.ip()) else {
                continue;
            };
            let (gw, tls) = (self.clone(), tls.clone());
            tokio::spawn(async move {
                let _permit = permit;
                if gw.accept(stream, addr.ip(), role, tls).await.is_err() {
                    // No addresses, ids or payloads in logs.
                    eprintln!("connection_error");
                }
            });
        }
    }

    async fn accept(
        &self,
        stream: TcpStream,
        ip: std::net::IpAddr,
        role: Role,
        tls: Option<TlsAcceptor>,
    ) -> anyhow::Result<()> {
        match tls {
            None => self.connection(stream, ip, role).await,
            Some(tls) => {
                let secured = tokio::time::timeout(UPGRADE_TIMEOUT, tls.accept(stream)).await;
                let Ok(Ok(stream)) = secured else {
                    // Missing, expired or foreign device certificate.
                    self.guard.violation(ip);
                    anyhow::bail!("tls rejected");
                };
                let revoked = stream
                    .get_ref()
                    .1
                    .peer_certificates()
                    .and_then(|c| c.first())
                    .is_none_or(|c| self.denied.contains(&certs::fingerprint(c)));
                if revoked {
                    self.guard.violation(ip);
                    anyhow::bail!("revoked certificate");
                }
                self.connection(stream, ip, role).await
            }
        }
    }
}

/// Plain-TCP relay with default limits, for tests and loopback development.
pub async fn serve(listener: TcpListener) -> anyhow::Result<()> {
    Gateway::default().serve(listener, Role::Any, None).await
}

enum Side {
    Node,
    Patient,
    Policy,
}

/// The only upgrade request let through: exact path, no query, no browser
/// origin, small headers.
fn waf(req: &Request, role: Role) -> Option<(Side, String)> {
    let headers: usize = req
        .headers()
        .iter()
        .map(|(k, v)| k.as_str().len() + v.len())
        .sum();
    if req.uri().query().is_some() || req.headers().contains_key("origin") || headers > 2048 {
        return None;
    }
    let path = req.uri().path();
    if let Some(id) = path.strip_prefix("/v1/policy/") {
        return (role != Role::Patient && valid_node_id(id)).then(|| (Side::Policy, id.to_owned()));
    }
    let (side, id) = match (
        path.strip_prefix("/v1/node/"),
        path.strip_prefix("/v1/patient/"),
    ) {
        (Some(id), _) if role != Role::Patient => (Side::Node, id),
        (_, Some(id)) if role != Role::Node => (Side::Patient, id),
        _ => return None,
    };
    valid_node_id(id).then(|| (side, id.to_owned()))
}

impl Gateway {
    async fn connection<S>(&self, stream: S, ip: std::net::IpAddr, role: Role) -> anyhow::Result<()>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        let mut route = None;
        #[allow(clippy::result_large_err)] // signature fixed by tungstenite
        let callback = |req: &Request, res: Response| {
            route = waf(req, role);
            if route.is_some() {
                Ok(res)
            } else {
                Err(ErrorResponse::new(Some("not found".into())))
            }
        };
        let mut config = WebSocketConfig::default();
        config.max_message_size = Some(FRAME_LEN);
        config.max_frame_size = Some(FRAME_LEN);
        let upgraded = tokio::time::timeout(
            UPGRADE_TIMEOUT,
            accept_hdr_async_with_config(stream, callback, Some(config)),
        )
        .await;
        let Ok(Ok(mut ws)) = upgraded else {
            self.guard.violation(ip);
            anyhow::bail!("upgrade rejected");
        };
        let waiting = &self.waiting;
        let Some((side, node_id)) = route else {
            return Ok(());
        };
        if let Side::Policy = side {
            return match &self.policies {
                Some(dir) => policy::serve(&mut ws, dir, &node_id).await,
                None => Ok(ws.close(None).await?),
            };
        }
        let (tx, rx) = mpsc::channel(QUEUE);
        let peer = match side {
            Side::Policy => return Ok(()),
            Side::Node => {
                let (paired, mut wait) = oneshot::channel();
                {
                    let mut map = waiting.lock().expect("lock");
                    let q = map.entry(node_id).or_default();
                    q.retain(|w| !w.paired.is_closed());
                    anyhow::ensure!(q.len() < MAX_WAITING_PER_NODE, "queue full");
                    q.push_back(Waiter {
                        to_node: tx,
                        paired,
                    });
                }
                // Watch for the node hanging up while it waits. It sends nothing yet.
                tokio::select! {
                    p = &mut wait => p?,
                    _ = ws.next() => return Ok(()),
                }
            }
            Side::Patient => {
                // Moved in so it drops with this arm; only the node keeps a clone.
                let tx = tx;
                loop {
                    let next = waiting
                        .lock()
                        .expect("lock")
                        .get_mut(&node_id)
                        .and_then(VecDeque::pop_front);
                    let Some(w) = next else {
                        send(&mut ws, &ServerMsg::PeerGone).await?;
                        return Ok(());
                    };
                    if w.paired.send(tx.clone()).is_ok() {
                        break w.to_node;
                    }
                }
            }
        };
        eprintln!("paired_side_ready");
        self.pipe(ws, rx, peer, ip).await
    }
}

async fn send<S>(ws: &mut WebSocketStream<S>, msg: &ServerMsg) -> anyhow::Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    ws.send(Message::Binary(to_frame(msg)?.into())).await?;
    Ok(())
}

impl Gateway {
    /// Forward until either side leaves. `rx` closes once the peer task ends.
    async fn pipe<S>(
        &self,
        mut ws: WebSocketStream<S>,
        mut rx: mpsc::Receiver<Vec<u8>>,
        peer: Outbox,
        ip: std::net::IpAddr,
    ) -> anyhow::Result<()>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        send(&mut ws, &ServerMsg::PeerJoined).await?;
        let limits = self.guard.limits().clone();
        let mut frames = Bucket::new(limits.frame_burst, limits.frames_per_sec);
        let idle = tokio::time::sleep(limits.idle_timeout);
        tokio::pin!(idle);
        loop {
            tokio::select! {
                () = &mut idle => break,
                from_peer = rx.recv() => match from_peer {
                    Some(bytes) => send(&mut ws, &ServerMsg::Relay(bytes)).await?,
                    None => {
                        send(&mut ws, &ServerMsg::PeerGone).await?;
                        break;
                    }
                },
                from_socket = ws.next() => {
                    let data = match from_socket {
                        None | Some(Ok(Message::Close(_))) => break,
                        Some(Ok(Message::Ping(_) | Message::Pong(_))) => continue,
                        Some(Ok(Message::Binary(b))) => b,
                        Some(Ok(_)) | Some(Err(_)) => {
                            self.guard.violation(ip);
                            let _ = send(&mut ws, &ServerMsg::Error(ErrorCode::BadFrame)).await;
                            break;
                        }
                    };
                    idle.as_mut().reset(tokio::time::Instant::now() + limits.idle_timeout);
                    if !frames.take() {
                        self.guard.violation(ip);
                        send(&mut ws, &ServerMsg::Error(ErrorCode::RateLimited)).await?;
                        break;
                    }
                    match from_frame::<ClientMsg>(&data) {
                        Ok(ClientMsg::Relay(bytes)) => {
                            if peer.send(bytes).await.is_err() {
                                send(&mut ws, &ServerMsg::PeerGone).await?;
                                break;
                            }
                        }
                        Ok(ClientMsg::Leave { .. }) => break,
                        _ => {
                            self.guard.violation(ip);
                            send(&mut ws, &ServerMsg::Error(ErrorCode::BadFrame)).await?;
                            break;
                        }
                    }
                }
            }
        }
        let _ = ws.close(None).await;
        Ok(())
    }
}
