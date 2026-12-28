//! Test driver: register, log in, send one marker, then stay alive so memory
//! can be inspected. `probe <relay> <node-id> <node-key> <prefix> <suffix>
//! [--tls <dir>]`. Synthetic data only.

use std::{path::Path, time::Duration};
use uncle_client::Client;
use uncle_contracts::tls;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    anyhow::ensure!(
        args.len() >= 5,
        "usage: probe <relay> <node> <key> <prefix> <suffix>"
    );
    let tls = match args.get(5..) {
        Some([flag, dir]) if flag == "--tls" => {
            Some(tls::client_from_dir(Path::new(dir), "device").map_err(|e| anyhow::anyhow!(e))?)
        }
        _ => None,
    };
    let key = uncle_client::parse_node_key(&args[2])?;
    let mut c = Client::connect(&args[0], &args[1], &key, tls).await?;
    let code = c
        .register("SYNTHETIC-probe-passphrase", "000", "SYNTHETIC-CONTACT")
        .await?;
    c.login(&code, "SYNTHETIC-probe-passphrase", "000").await?;
    let marker = format!("{}{}", args[3], args[4]);
    let (_, hotline) = c.say(&marker).await?;
    println!("ok {}", hotline.unwrap_or_default());
    tokio::time::sleep(Duration::from_secs(20)).await;
    std::hint::black_box(&marker);
    Ok(())
}
