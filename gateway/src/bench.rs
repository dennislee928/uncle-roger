//! RQ3: cost of the hybrid X25519 + ML-KEM-768 TLS key exchange, measured by
//! running handshakes in memory. This covers the transport to the gateway only;
//! the end-to-end Olm session is not post-quantum.

use crate::certs;
use std::{sync::Arc, time::Instant};
use tokio_rustls::rustls::{
    crypto::{aws_lc_rs, CryptoProvider, SupportedKxGroup},
    pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer, ServerName},
    ClientConfig, ClientConnection, NamedGroup, RootCertStore, ServerConfig, ServerConnection,
};

pub struct Sample {
    pub name: &'static str,
    /// Median of the handshakes, in microseconds of CPU on this machine.
    pub median_us: u128,
    pub p95_us: u128,
    pub bytes: usize,
    pub negotiated: NamedGroup,
}

fn provider(group: &'static dyn SupportedKxGroup) -> Arc<CryptoProvider> {
    Arc::new(CryptoProvider {
        kx_groups: vec![group],
        ..aws_lc_rs::default_provider()
    })
}

fn handshake(
    client: &Arc<ClientConfig>,
    server: &Arc<ServerConfig>,
) -> anyhow::Result<(usize, NamedGroup)> {
    let mut c = ClientConnection::new(client.clone(), ServerName::try_from("localhost")?)?;
    let mut s = ServerConnection::new(server.clone())?;
    let mut bytes = 0;
    while c.is_handshaking() || s.is_handshaking() {
        let mut wire = Vec::new();
        while c.wants_write() {
            c.write_tls(&mut wire)?;
        }
        bytes += wire.len();
        let mut r = &wire[..];
        while !r.is_empty() {
            s.read_tls(&mut r)?;
            s.process_new_packets()?;
        }
        wire.clear();
        while s.wants_write() {
            s.write_tls(&mut wire)?;
        }
        bytes += wire.len();
        let mut r = &wire[..];
        while !r.is_empty() {
            c.read_tls(&mut r)?;
            c.process_new_packets()?;
        }
    }
    let group = c
        .negotiated_key_exchange_group()
        .ok_or_else(|| anyhow::anyhow!("no group"))?;
    Ok((bytes, group.name()))
}

pub fn run(iterations: usize) -> anyhow::Result<Vec<Sample>> {
    anyhow::ensure!(iterations > 0, "need at least one iteration");
    let dir = std::env::temp_dir().join(format!("uncle-bench-{}", std::process::id()));
    certs::generate(&dir, &["localhost".into()])?;
    let cert = CertificateDer::from_pem_file(dir.join("server/server.pem"))?;
    let key = PrivateKeyDer::from_pem_file(dir.join("server/server.key"))?;
    let mut roots = RootCertStore::empty();
    roots.add(CertificateDer::from_pem_file(dir.join("device/ca.pem"))?)?;
    std::fs::remove_dir_all(&dir)?;

    let groups: [(&'static str, &'static dyn SupportedKxGroup); 2] = [
        ("X25519", aws_lc_rs::kx_group::X25519),
        ("X25519MLKEM768", aws_lc_rs::kx_group::X25519MLKEM768),
    ];
    groups
        .into_iter()
        .map(|(name, group)| {
            let server = Arc::new(
                ServerConfig::builder_with_provider(provider(group))
                    .with_safe_default_protocol_versions()?
                    .with_no_client_auth()
                    .with_single_cert(vec![cert.clone()], key.clone_key())?,
            );
            let mut client = ClientConfig::builder_with_provider(provider(group))
                .with_safe_default_protocol_versions()?
                .with_root_certificates(roots.clone())
                .with_no_client_auth();
            // Measure full handshakes only.
            client.resumption = tokio_rustls::rustls::client::Resumption::disabled();
            let client = Arc::new(client);
            let mut times = Vec::with_capacity(iterations);
            let mut last = None;
            for _ in 0..iterations {
                let start = Instant::now();
                last = Some(handshake(&client, &server)?);
                times.push(start.elapsed().as_micros());
            }
            times.sort_unstable();
            let (bytes, negotiated) = last.expect("at least one iteration");
            Ok(Sample {
                name,
                median_us: times[times.len() / 2],
                p95_us: times[(times.len() * 95 / 100).min(times.len() - 1)],
                bytes,
                negotiated,
            })
        })
        .collect()
}
