//! Development PKI: one CA for patient devices, one for ward nodes. Device
//! certificates are short-lived and stand in for the plan's short-lived ticket.

use rcgen::{
    BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair,
};
use sha2::{Digest, Sha256};
use std::{fs, io::Write, path::Path};
use time::{Duration, OffsetDateTime};
use tokio_rustls::rustls::pki_types::{pem::PemObject, CertificateDer};

fn params(name: &str, sans: Vec<String>, hours: i64) -> anyhow::Result<CertificateParams> {
    let mut p = CertificateParams::new(sans)?;
    p.distinguished_name.push(DnType::CommonName, name);
    p.not_before = OffsetDateTime::now_utc() - Duration::minutes(5);
    p.not_after = OffsetDateTime::now_utc() + Duration::hours(hours);
    Ok(p)
}

fn secret(path: &Path, pem: &str) -> anyhow::Result<()> {
    let mut o = fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    o.open(path)?.write_all(pem.as_bytes())?;
    Ok(())
}

/// Writes `server-ca.pem`, then `server/`, `device/`, `node/` and
/// `staff/` directories. `node/` also holds the staff interface certificate.
/// CA private keys are never written out: rerun to rotate everything.
pub fn generate(dir: &Path, server_names: &[String]) -> anyhow::Result<()> {
    for d in ["server", "device", "node", "staff"] {
        fs::create_dir_all(dir.join(d))?;
    }
    let ca = |name: &str| -> anyhow::Result<(String, Issuer<'static, KeyPair>)> {
        let mut p = params(name, vec![], 24 * 30)?;
        p.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let key = KeyPair::generate()?;
        let pem = p.self_signed(&key)?.pem();
        Ok((pem, Issuer::new(p, key)))
    };
    let leaf = |issuer: &Issuer<'static, KeyPair>,
                out: &str,
                name: &str,
                sans: Vec<String>,
                usage: ExtendedKeyUsagePurpose,
                hours: i64|
     -> anyhow::Result<()> {
        let mut p = params(name, sans, hours)?;
        p.extended_key_usages = vec![usage];
        let key = KeyPair::generate()?;
        let cert = p.signed_by(&key, issuer)?;
        fs::write(dir.join(out).join(format!("{name}.pem")), cert.pem())?;
        secret(
            &dir.join(out).join(format!("{name}.key")),
            &key.serialize_pem(),
        )
    };
    let (server_ca, server_issuer) = ca("uncle-server-ca")?;
    let (device_ca, device_issuer) = ca("uncle-device-ca")?;
    let (node_ca, node_issuer) = ca("uncle-node-ca")?;
    let (admin_ca, admin_issuer) = ca("uncle-admin-ca")?;
    let (staff_ca, staff_issuer) = ca("uncle-staff-ca")?;
    leaf(
        &server_issuer,
        "server",
        "server",
        server_names.to_vec(),
        ExtendedKeyUsagePurpose::ServerAuth,
        24 * 7,
    )?;
    fs::write(dir.join("server/device-ca.pem"), device_ca)?;
    fs::write(dir.join("server/node-ca.pem"), node_ca)?;
    for (out, issuer, hours) in [
        ("device", &device_issuer, 24),
        ("node", &node_issuer, 24 * 7),
    ] {
        fs::write(dir.join(out).join("ca.pem"), &server_ca)?;
        leaf(
            issuer,
            out,
            out,
            vec![],
            ExtendedKeyUsagePurpose::ClientAuth,
            hours,
        )?;
    }
    // The node's staff interface has its own CA, so its key cannot be used to
    // pose as the gateway.
    leaf(
        &admin_issuer,
        "node",
        "admin",
        server_names.to_vec(),
        ExtendedKeyUsagePurpose::ServerAuth,
        24 * 7,
    )?;
    fs::write(dir.join("node/staff-ca.pem"), staff_ca)?;
    fs::write(dir.join("staff/ca.pem"), admin_ca)?;
    leaf(
        &staff_issuer,
        "staff",
        "staff",
        vec![],
        ExtendedKeyUsagePurpose::ClientAuth,
        24,
    )?;
    Ok(())
}

pub fn fingerprint(der: &[u8]) -> [u8; 32] {
    Sha256::digest(der).into()
}

pub fn fingerprint_pem(path: &Path) -> anyhow::Result<[u8; 32]> {
    let der = CertificateDer::from_pem_file(path)?;
    Ok(fingerprint(&der))
}
