//! Staff console: a page served on this machine only. The staff signing key
//! stays here; the ward node receives signed actions over mutual TLS.
#![forbid(unsafe_code)]

mod web;

pub use web::serve;

use ed25519_dalek::{Signer, SigningKey};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    sync::Arc,
    time::Duration,
};
use tokio_rustls::rustls::{pki_types::ServerName, ClientConfig, ClientConnection, StreamOwned};
use uncle_contracts::{
    admin::{session_digest, Act, Hello, Reply, Request},
    app::staff_digest,
};

pub struct Node {
    /// `host:port` of the node's staff interface.
    pub addr: String,
    pub tls: Arc<ClientConfig>,
    pub staff: String,
    pub key: SigningKey,
}

const MAX_REPLY: u64 = 4 * 1024 * 1024;

impl Node {
    fn exchange(&self, request: impl FnOnce(&Hello) -> Request) -> anyhow::Result<Reply> {
        let host = self
            .addr
            .rsplit_once(':')
            .ok_or_else(|| anyhow::anyhow!("address needs a port"))?
            .0;
        let tcp = TcpStream::connect(&self.addr)?;
        tcp.set_read_timeout(Some(Duration::from_secs(10)))?;
        tcp.set_write_timeout(Some(Duration::from_secs(10)))?;
        let name = ServerName::try_from(host.to_owned())?;
        let tls = ClientConnection::new(self.tls.clone(), name)?;
        let mut stream = BufReader::new(StreamOwned::new(tls, tcp));
        let mut line = String::new();
        (&mut stream).take(MAX_REPLY).read_line(&mut line)?;
        let hello: Hello = serde_json::from_str(&line)?;
        let mut out = serde_json::to_vec(&request(&hello))?;
        out.push(b'\n');
        stream.get_mut().write_all(&out)?;
        stream.get_mut().flush()?;
        line.clear();
        (&mut stream).take(MAX_REPLY).read_line(&mut line)?;
        Ok(serde_json::from_str(&line)?)
    }

    pub fn list(&self) -> anyhow::Result<Reply> {
        self.exchange(|_| Request::List)
    }

    /// `note` is the reason or note; for an acknowledgement, the alert kind.
    pub fn act(&self, act: Act, id: &str, note: &str) -> anyhow::Result<Reply> {
        self.exchange(|hello| {
            let sign = |digest: [u8; 32]| hex::encode(self.key.sign(&digest).to_bytes());
            Request::Do {
                act,
                id: id.into(),
                staff: self.staff.clone(),
                note: note.into(),
                signature: sign(staff_digest(act.name(), id, &self.staff, note)),
                session: sign(session_digest(&hello.nonce, act, id, &self.staff)),
            }
        })
    }
}
