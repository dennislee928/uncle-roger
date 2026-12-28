//! The console against a real node staff interface, and the page from outside.

use ed25519_dalek::SigningKey;
use std::{
    io::{Read, Write},
    net::TcpStream,
    sync::Arc,
};
use uncle_console::{serve, Node};
use uncle_contracts::{
    admin::{Act, Reply},
    tls,
};
use uncle_node::{admin, vault::Vault};

struct Ward {
    dir: tempfile::TempDir,
    vault: Arc<Vault>,
    addr: String,
}

async fn ward() -> Ward {
    let dir = tempfile::tempdir().unwrap();
    let pki = dir.path().join("pki");
    uncle_gateway::certs::generate(&pki, &["127.0.0.1".into()]).unwrap();
    Vault::init(&dir.path().join("data"), "ward-a").unwrap();
    let vault = Arc::new(Vault::open(&dir.path().join("data")).unwrap());
    let key = SigningKey::from_bytes(&[1; 32]);
    vault
        .register_key("staff", "nurse-1", &hex::encode(key.verifying_key()))
        .unwrap();
    let node = pki.join("node");
    let config = tls::server(
        &node.join("admin.pem"),
        &node.join("admin.key"),
        &node.join("staff-ca.pem"),
    )
    .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    tokio::spawn(admin::serve(listener, vault.clone(), config));
    Ward { dir, vault, addr }
}

impl Ward {
    fn console(&self, cert: &str, key: u8) -> Node {
        Node {
            addr: self.addr.clone(),
            tls: tls::client_from_dir(&self.dir.path().join("pki").join(cert), cert).unwrap(),
            staff: "nurse-1".into(),
            key: SigningKey::from_bytes(&[key; 32]),
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_staff_certificate_and_the_staff_key_can_act() {
    let w = ward().await;
    let id = w
        .vault
        .open_review("0123456789abcdef", "<script>x")
        .unwrap();
    let console = w.console("staff", 1);
    let Reply::Lists {
        reviews,
        unacknowledged,
        ..
    } = console.list().unwrap()
    else {
        panic!("no lists")
    };
    assert_eq!((reviews.len(), unacknowledged.len()), (1, 1));

    // A patient device certificate is not a staff certificate.
    let mut outsider = w.console("staff", 1);
    outsider.tls = tls::client_from_dir(&w.dir.path().join("pki/device"), "device").unwrap();
    assert!(outsider.list().is_err());
    // The right certificate with someone else's key signs nothing.
    let wrong = w.console("staff", 2).act(Act::Ack, &id, "review");
    assert!(matches!(wrong, Ok(Reply::Error(_))), "{wrong:?}");

    assert!(matches!(
        console.act(Act::Ack, &id, "review"),
        Ok(Reply::Done(_))
    ));
    assert!(w.vault.unacknowledged().unwrap().is_empty());
    assert!(matches!(
        console.act(Act::Escalate, &id, "no answer"),
        Ok(Reply::Done(_))
    ));
    // The new event is a new alert.
    assert_eq!(
        w.vault.unacknowledged().unwrap()[0].kind,
        "risk_unresponsive"
    );
    assert!(w.vault.verify_audit().unwrap() >= 3);
}

fn http(addr: std::net::SocketAddr, request: String) -> String {
    let mut s = TcpStream::connect(addr).unwrap();
    s.write_all(request.as_bytes()).unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    out
}

#[tokio::test(flavor = "multi_thread")]
async fn the_page_needs_the_token_and_host_and_escapes_what_it_shows() {
    let w = ward().await;
    let id = w
        .vault
        .open_review("0123456789abcdef", "<script>x")
        .unwrap();
    let node = w.console("staff", 1);
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let addr = server.server_addr().to_ip().unwrap();
    std::thread::spawn(move || serve(&server, &node, "secret"));

    tokio::task::spawn_blocking(move || {
        let get = |path: &str, host: &str| {
            http(
                addr,
                format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"),
            )
        };
        let host = addr.to_string();
        assert!(get("/", &host).starts_with("HTTP/1.1 403"));
        assert!(get("/?t=wrong", &host).starts_with("HTTP/1.1 403"));
        // DNS rebinding: a foreign name that resolves here.
        assert!(get("/?t=secret", "evil.example").starts_with("HTTP/1.1 403"));
        let page = get("/?t=secret", &host);
        assert!(page.contains("&lt;script&gt;x") && !page.contains("<script>"));

        let post = |body: String| {
            http(
                addr,
                format!(
                    "POST /act HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                ),
            )
        };
        assert!(post(format!("act=ack&id={id}&note=review")).starts_with("HTTP/1.1 403"));
        assert!(post(format!("t=secret&act=ack&id={id}&note=review")).contains("已確認"));
    })
    .await
    .unwrap();
    assert!(w.vault.unacknowledged().unwrap().is_empty());
}
