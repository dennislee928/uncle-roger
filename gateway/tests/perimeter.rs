//! Phase 2: what the DMZ gateway lets through.

use futures_util::{SinkExt, StreamExt};
use std::{path::Path, sync::Arc, time::Duration};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::rustls::ClientConfig;
use tokio_tungstenite::{
    connect_async_tls_with_config,
    tungstenite::{client::IntoClientRequest, http::Request, Message},
    Connector, MaybeTlsStream, WebSocketStream,
};
use uncle_contracts::{from_frame, snow_proto::ServerMsg, tls, to_frame};
use uncle_gateway::{certs, Gateway, Limits, Role};

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

struct Pki {
    dir: tempfile::TempDir,
}

impl Pki {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        certs::generate(dir.path(), &["127.0.0.1".into()]).unwrap();
        Self { dir }
    }

    fn client(&self, name: &str) -> Arc<ClientConfig> {
        tls::client_from_dir(&self.dir.path().join(name), name).unwrap()
    }

    async fn listen(&self, gw: &Gateway, role: Role, ca: &str) -> String {
        let s: &Path = &self.dir.path().join("server");
        let config =
            tls::server(&s.join("server.pem"), &s.join("server.key"), &s.join(ca)).unwrap();
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("wss://{}", l.local_addr().unwrap());
        let gw = gw.clone();
        tokio::spawn(async move { gw.serve(l, role, Some(config)).await });
        url
    }
}

async fn open(req: impl IntoClientRequest + Unpin, tls: Option<Arc<ClientConfig>>) -> Option<Ws> {
    let connector = tls.map(Connector::Rustls);
    let attempt = connect_async_tls_with_config(req, None, false, connector);
    let (ws, _) = tokio::time::timeout(Duration::from_secs(5), attempt)
        .await
        .ok()?
        .ok()?;
    Some(ws)
}

/// The upgrade succeeded and the gateway speaks to us.
async fn served(ws: Option<Ws>) -> bool {
    let Some(mut ws) = ws else { return false };
    matches!(
        tokio::time::timeout(Duration::from_secs(5), ws.next()).await,
        Ok(Some(Ok(Message::Binary(_))))
    )
}

#[tokio::test]
async fn only_the_right_device_certificate_gets_in() {
    let (pki, foreign) = (Pki::new(), Pki::new());
    let gw = Gateway::default();
    let patient = pki.listen(&gw, Role::Patient, "device-ca.pem").await;
    let node = pki.listen(&gw, Role::Node, "node-ca.pem").await;
    let p = format!("{patient}/v1/patient/ward-a");

    assert!(served(open(&p, Some(pki.client("device"))).await).await);
    // No TLS, a node certificate, and a device of another hospital.
    assert!(open(p.replace("wss", "ws"), None).await.is_none());
    assert!(!served(open(&p, Some(pki.client("node"))).await).await);
    assert!(!served(open(&p, Some(foreign.client("device"))).await).await);
    // A patient device cannot register as a node.
    let n = format!("{node}/v1/node/ward-a");
    assert!(open(&n, Some(pki.client("device"))).await.is_none());
    assert!(open(&n, Some(pki.client("node"))).await.is_some());
    assert!(gw.stats().violations >= 4);
}

#[tokio::test]
async fn the_upgrade_request_is_filtered() {
    let pki = Pki::new();
    let gw = Gateway::default();
    let url = pki.listen(&gw, Role::Patient, "device-ca.pem").await;
    let cfg = || Some(pki.client("device"));
    for path in [
        "/v1/patient/ward-a?x=1",
        "/v1/node/ward-a",
        "/v1/patient/../node/ward-a",
        "/v1/patient/a%2Fb",
        "/admin",
    ] {
        assert!(
            open(format!("{url}{path}"), cfg()).await.is_none(),
            "{path}"
        );
    }
    let mut browser: Request<()> = format!("{url}/v1/patient/ward-a")
        .into_client_request()
        .unwrap();
    browser
        .headers_mut()
        .insert("origin", "https://evil.example".parse().unwrap());
    assert!(open(browser, cfg()).await.is_none());
}

#[tokio::test]
async fn frame_floods_are_cut_off() {
    let pki = Pki::new();
    let gw = Gateway::new(Limits {
        frame_burst: 5.0,
        frames_per_sec: 0.0,
        ..Limits::default()
    });
    let patient = pki.listen(&gw, Role::Patient, "device-ca.pem").await;
    let node = pki.listen(&gw, Role::Node, "node-ca.pem").await;
    let _node = open(format!("{node}/v1/node/ward-a"), Some(pki.client("node")))
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let mut p = open(
        format!("{patient}/v1/patient/ward-a"),
        Some(pki.client("device")),
    )
    .await
    .unwrap();
    let frame = to_frame(&uncle_contracts::snow_proto::ClientMsg::Relay(vec![1])).unwrap();
    for _ in 0..8 {
        let _ = p.send(Message::Binary(frame.clone().into())).await;
    }
    let mut limited = false;
    while let Ok(Some(Ok(Message::Binary(b)))) =
        tokio::time::timeout(Duration::from_secs(5), p.next()).await
    {
        limited |= matches!(from_frame::<ServerMsg>(&b), Ok(ServerMsg::Error(_)));
    }
    assert!(limited);
}

#[tokio::test]
async fn repeated_violations_block_the_address() {
    let pki = Pki::new();
    let gw = Gateway::new(Limits {
        violations_before_block: 3,
        ..Limits::default()
    });
    let url = pki.listen(&gw, Role::Patient, "device-ca.pem").await;
    let good = format!("{url}/v1/patient/ward-a");
    for _ in 0..3 {
        assert!(open(format!("{url}/admin"), Some(pki.client("device")))
            .await
            .is_none());
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(open(&good, Some(pki.client("device"))).await.is_none());
    assert_eq!(gw.stats().blocks, 1);
}

#[tokio::test]
async fn connection_floods_are_refused() {
    let pki = Pki::new();
    let gw = Gateway::new(Limits {
        connect_burst: 2.0,
        connects_per_sec: 0.0,
        ..Limits::default()
    });
    let url = pki.listen(&gw, Role::Patient, "device-ca.pem").await;
    let good = format!("{url}/v1/patient/ward-a");
    for _ in 0..2 {
        assert!(open(&good, Some(pki.client("device"))).await.is_some());
    }
    assert!(open(&good, Some(pki.client("device"))).await.is_none());
    assert!(gw.stats().refused >= 1);
}

#[tokio::test]
async fn a_revoked_certificate_is_refused() {
    let pki = Pki::new();
    let fp = certs::fingerprint_pem(&pki.dir.path().join("device/device.pem")).unwrap();
    let gw = Gateway::default().deny([fp]);
    let url = pki.listen(&gw, Role::Patient, "device-ca.pem").await;
    let ws = open(
        format!("{url}/v1/patient/ward-a"),
        Some(pki.client("device")),
    )
    .await;
    assert!(!served(ws).await);
}

#[test]
fn hybrid_key_exchange_is_negotiated_and_costs_bytes() {
    let samples = uncle_gateway::bench::run(5).unwrap();
    assert_eq!(samples.len(), 2);
    assert_ne!(samples[0].negotiated, samples[1].negotiated);
    // ML-KEM-768 adds about 1.2 kB each way.
    assert!(samples[1].bytes > samples[0].bytes + 2000);
}
