use std::path::Path;
use tokio::{net::TcpListener, task::JoinSet};
use uncle_contracts::tls;
use uncle_gateway::{bench, certs, Gateway, Limits, Role};

const USAGE: &str = "usage:
  uncle-gateway gencerts <dir> <server-name>...
  uncle-gateway run <cert-dir>/server [--deny <fingerprint-file>] [--policy-dir <dir>]
                    <patient-addr> <node-addr>...
  uncle-gateway fingerprint <cert.pem>   (add the line to a deny file, then restart)
  uncle-gateway bench-kx [iterations]
  uncle-gateway dev [--policy-dir <dir>] [addr]   (plain TCP, loopback only)";

fn denied(path: &str) -> anyhow::Result<Vec<[u8; 32]>> {
    std::fs::read_to_string(path)?
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let mut f = [0u8; 32];
            hex::decode_to_slice(l.trim(), &mut f)?;
            Ok(f)
        })
        .collect()
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut gateway = Gateway::new(Limits::default());
    if let Some(i) = args.iter().position(|a| a == "--deny") {
        anyhow::ensure!(i + 1 < args.len(), USAGE);
        gateway = gateway.deny(denied(&args[i + 1])?);
        args.drain(i..i + 2);
    }
    if let Some(i) = args.iter().position(|a| a == "--policy-dir") {
        anyhow::ensure!(i + 1 < args.len(), USAGE);
        gateway = gateway.policies(args[i + 1].clone().into());
        args.drain(i..i + 2);
    }
    match args.first().map(String::as_str) {
        Some("gencerts") if args.len() >= 3 => certs::generate(Path::new(&args[1]), &args[2..])?,
        Some("fingerprint") if args.len() == 2 => {
            println!(
                "{}",
                hex::encode(certs::fingerprint_pem(Path::new(&args[1]))?)
            );
        }
        Some("bench-kx") => {
            let n = args.get(1).map_or(Ok(200), |a| a.parse())?;
            for s in bench::run(n)? {
                println!(
                    "{}: median {} us, p95 {} us, {} handshake bytes",
                    s.name, s.median_us, s.p95_us, s.bytes
                );
            }
        }
        Some("run") if args.len() >= 4 => {
            let dir = Path::new(&args[1]);
            let load = |ca: &str| {
                tls::server(
                    &dir.join("server.pem"),
                    &dir.join("server.key"),
                    &dir.join(ca),
                )
                .map_err(|e| anyhow::anyhow!(e))
            };
            let (devices, nodes) = (load("device-ca.pem")?, load("node-ca.pem")?);
            let mut tasks = JoinSet::new();
            for (i, addr) in args[2..].iter().enumerate() {
                let (role, config) = if i == 0 {
                    (Role::Patient, devices.clone())
                } else {
                    (Role::Node, nodes.clone())
                };
                let listener = TcpListener::bind(addr).await?;
                eprintln!("listening {role:?} {}", listener.local_addr()?);
                let gateway = gateway.clone();
                tasks.spawn(async move { gateway.serve(listener, role, Some(config)).await });
            }
            if let Some(done) = tasks.join_next().await {
                done??;
            }
        }
        Some("dev") => {
            let addr = args.get(1).map_or("127.0.0.1:8700", String::as_str);
            let listener = TcpListener::bind(addr).await?;
            anyhow::ensure!(
                listener.local_addr()?.ip().is_loopback(),
                "plain TCP is only allowed on loopback"
            );
            eprintln!("relay_listening {}", listener.local_addr()?);
            gateway.serve(listener, Role::Any, None).await?;
        }
        _ => anyhow::bail!(USAGE),
    }
    Ok(())
}
