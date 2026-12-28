use ed25519_dalek::SigningKey;
use rand::{rngs::OsRng, RngCore};
use std::path::Path;
use uncle_console::{serve, Node};

const USAGE: &str = "usage:
  uncle-console <node-host:port> <cert-dir>/staff <staff-id> <key-file> [port]";

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    anyhow::ensure!(matches!(args.len(), 4 | 5), USAGE);
    let mut key = [0u8; 32];
    hex::decode_to_slice(std::fs::read_to_string(&args[3])?.trim(), &mut key)?;
    let node = Node {
        addr: args[0].clone(),
        tls: uncle_contracts::tls::client_from_dir(Path::new(&args[1]), "staff")
            .map_err(|e| anyhow::anyhow!(e))?,
        staff: args[2].clone(),
        key: SigningKey::from_bytes(&key),
    };
    let port: u16 = args.get(4).map_or(Ok(8750), |p| p.parse())?;
    let server =
        tiny_http::Server::http(("127.0.0.1", port)).map_err(|e| anyhow::anyhow!("{e}"))?;
    let mut token = [0u8; 16];
    OsRng.fill_bytes(&mut token);
    let token = hex::encode(token);
    let addr = server
        .server_addr()
        .to_ip()
        .ok_or_else(|| anyhow::anyhow!("no address"))?;
    println!("open http://{addr}/?t={token}");
    serve(&server, &node, &token)
}
