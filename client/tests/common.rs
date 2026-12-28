#![allow(dead_code)]
use std::{fs, path::Path, sync::Arc, time::Duration};
use tokio::net::TcpListener;
use uncle_client::Client;
use uncle_node::{
    app::App,
    cbt::Content,
    model::{Model, RuleModel},
    vault::Vault,
};

pub const PASS: &str = "SYNTHETIC-今天下雪了想喝茶";
pub const LAST3: &str = "678";
pub const CONTACT: &str = "SYNTHETIC-CONTACT-0900-000-678";

pub struct Stack {
    pub url: String,
    pub vault: Arc<Vault>,
    pub dir: tempfile::TempDir,
}

pub async fn listener() -> (TcpListener, String) {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}", l.local_addr().unwrap());
    (l, url)
}

pub async fn start_with(model: Arc<dyn Model>, answer_timeout: Duration) -> Stack {
    let (l, url) = listener().await;
    tokio::spawn(uncle_gateway::serve(l));
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    Vault::init(&data, "ward-a").unwrap();
    let vault = Arc::new(Vault::open(&data).unwrap());
    let app = Arc::new(App {
        vault: vault.clone(),
        model,
        content: Content::load().unwrap(),
        hotline: "1925".into(),
        answer_timeout,
        agents_enabled: true,
        model_name: None,
    });
    let u = url.clone();
    tokio::spawn(async move { uncle_node::run(&u, app, None).await });
    tokio::time::sleep(Duration::from_millis(200)).await;
    Stack { url, vault, dir }
}

pub async fn start() -> Stack {
    start_with(Arc::new(RuleModel), Duration::from_secs(300)).await
}

impl Stack {
    pub async fn connect(&self) -> Client {
        // The node needs a moment to open its next waiting socket.
        tokio::time::sleep(Duration::from_millis(100)).await;
        Client::connect(
            &self.url,
            "ward-a",
            &self.vault.identity.verifying_key(),
            None,
        )
        .await
        .unwrap()
    }

    /// A registered and logged-in patient.
    pub async fn patient(&self) -> (Client, String) {
        let mut c = self.connect().await;
        let code = c.register(PASS, LAST3, CONTACT).await.unwrap();
        c.login(&code, PASS, LAST3).await.unwrap();
        (c, code)
    }

    /// Every byte the node has written.
    pub fn stored(&self) -> Vec<u8> {
        fn walk(p: &Path, out: &mut Vec<u8>) {
            for e in fs::read_dir(p).unwrap() {
                let path = e.unwrap().path();
                if path.is_dir() {
                    walk(&path, out);
                } else {
                    out.extend(fs::read(path).unwrap());
                }
            }
        }
        let mut out = Vec::new();
        walk(self.dir.path(), &mut out);
        out
    }
}

pub fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack
        .windows(needle.len())
        .any(|w| w == needle.as_bytes())
}
