//! Mutual TLS configuration from PEM files.

use std::{error::Error, path::Path, sync::Arc};
use tokio_rustls::rustls::{
    crypto::aws_lc_rs,
    pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer},
    server::WebPkiClientVerifier,
    ClientConfig, RootCertStore, ServerConfig,
};

type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

fn certs(p: &Path) -> Result<Vec<CertificateDer<'static>>> {
    Ok(CertificateDer::pem_file_iter(p)?.collect::<std::result::Result<_, _>>()?)
}

fn roots(p: &Path) -> Result<RootCertStore> {
    let mut store = RootCertStore::empty();
    for c in certs(p)? {
        store.add(c)?;
    }
    Ok(store)
}

/// Server side: only clients holding a certificate from `client_ca` get through.
pub fn server(cert: &Path, key: &Path, client_ca: &Path) -> Result<Arc<ServerConfig>> {
    let provider = Arc::new(aws_lc_rs::default_provider());
    let verifier =
        WebPkiClientVerifier::builder_with_provider(Arc::new(roots(client_ca)?), provider.clone())
            .build()?;
    Ok(Arc::new(
        ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()?
            .with_client_cert_verifier(verifier)
            .with_single_cert(certs(cert)?, PrivateKeyDer::from_pem_file(key)?)?,
    ))
}

pub fn client(server_ca: &Path, cert: &Path, key: &Path) -> Result<Arc<ClientConfig>> {
    Ok(Arc::new(
        ClientConfig::builder_with_provider(Arc::new(aws_lc_rs::default_provider()))
            .with_safe_default_protocol_versions()?
            .with_root_certificates(roots(server_ca)?)
            .with_client_auth_cert(certs(cert)?, PrivateKeyDer::from_pem_file(key)?)?,
    ))
}

/// `<dir>/ca.pem`, `<dir>/<name>.pem`, `<dir>/<name>.key`.
pub fn client_from_dir(dir: &Path, name: &str) -> Result<Arc<ClientConfig>> {
    client(
        &dir.join("ca.pem"),
        &dir.join(format!("{name}.pem")),
        &dir.join(format!("{name}.key")),
    )
}
