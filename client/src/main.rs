use std::{io::BufRead, path::Path};
use uncle_client::Client;
use uncle_contracts::{
    app::{Request, Response},
    tls,
};

const USAGE: &str = "usage: uncle-client <ws[s]://relay> <node-id> <node-public-key> register|<patient-code> [--tls <cert-dir>/device] [--stdin-secrets]
       uncle-client bench-guess
commands while chatting: /summary /habits /delete <id> /grant <doctor> <days> /revoke <doctor> /deactivate /quit
--stdin-secrets reads the passphrase from standard input, for tests with synthetic data.";

const AGREEMENT: &str = "服務契約（原型 0.1，僅供合成資料測試，未經法律與臨床審閱）
- 一般情況下，只有你和代理讀得到內容；醫師要你同意才能看。
- 偵測到明確的自傷或傷人風險，或疑似風險而你沒有回應且值班人員確認時，
  值班人員可以解開你預留的聯絡方式（只有聯絡方式，不含對話）。每次都會留紀錄並告知你。
- 密語無法重設。遺失後舊檔案無法復原。
- 這不是診斷或治療。緊急時請打 1925 或前往急診。
輸入「同意」繼續：";

fn ask(prompt: &str) -> anyhow::Result<String> {
    println!("{prompt}");
    let mut line = String::new();
    anyhow::ensure!(
        std::io::stdin().lock().read_line(&mut line)? > 0,
        "input closed"
    );
    Ok(line.trim().to_owned())
}

/// Hidden terminal prompt, or a plain line when scripted.
fn secret(prompt: &str, scripted: bool) -> anyhow::Result<String> {
    if scripted {
        ask(prompt)
    } else {
        Ok(rpassword::prompt_password(prompt)?)
    }
}

/// RQ2: cost of one offline guess, with and without Argon2id.
fn bench_guess() -> anyhow::Result<()> {
    use std::time::Instant;
    use uncle_contracts::pake::patient_secret;
    let s = patient_secret("SYNTHETIC-bench-passphrase", "000").map_err(|e| anyhow::anyhow!(e))?;
    let start = Instant::now();
    for _ in 0..100_000 {
        std::hint::black_box(uncle_client::sha256(std::hint::black_box(&s)));
    }
    let plain = start.elapsed().as_secs_f64() / 100_000.0;
    let start = Instant::now();
    for _ in 0..10 {
        uncle_client::argon2id(&s)?;
    }
    let slow = start.elapsed().as_secs_f64() / 10.0;
    println!("sha256: {:.3} us per guess", plain * 1e6);
    println!(
        "argon2id: {:.1} ms per guess, {:.0}x slower",
        slow * 1e3,
        slow / plain
    );
    Ok(())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if args == ["bench-guess"] {
        return bench_guess();
    }
    let scripted = args.iter().any(|a| a == "--stdin-secrets");
    args.retain(|a| a != "--stdin-secrets");
    let (relay, node_id, key, mode, tls) = match &args[..] {
        [r, n, k, m] => (r, n, k, m, None),
        [r, n, k, m, flag, dir] if flag == "--tls" => (
            r,
            n,
            k,
            m,
            Some(tls::client_from_dir(Path::new(dir), "device").map_err(|e| anyhow::anyhow!(e))?),
        ),
        _ => anyhow::bail!(USAGE),
    };
    let key = uncle_client::parse_node_key(key)?;
    let mut client = Client::connect(relay, node_id, &key, tls).await?;
    eprintln!("node verified; prototype, synthetic data only");

    if mode == "register" {
        anyhow::ensure!(ask(AGREEMENT)? == "同意", "not accepted");
        let passphrase = secret("自訂密語文字（至少 8 個字）：", scripted)?;
        let again = secret("再輸入一次：", scripted)?;
        anyhow::ensure!(passphrase == again, "the two entries differ");
        let last3 = secret("手機末三碼：", scripted)?;
        let contact = ask("預留聯絡方式（測試請填假資料）：")?;
        let code = client.register(&passphrase, &last3, &contact).await?;
        println!("你的代號：{code}（請記在這台裝置上，登入時需要）");
        client.close().await;
        return Ok(());
    }

    let passphrase = secret("密語文字：", scripted)?;
    let last3 = secret("手機末三碼：", scripted)?;
    let (greeting, notices) = client.login(mode, &passphrase, &last3).await?;
    notices.iter().for_each(|n| println!("〔通知〕{n}"));
    println!("{greeting}");
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        let words: Vec<&str> = line.split_whitespace().collect();
        let request = match words[..] {
            [] => continue,
            ["/quit"] => break,
            ["/summary"] => Request::Summary,
            ["/habits"] => Request::Habits,
            ["/delete", id] => Request::DeleteHabit { id: id.into() },
            ["/grant", doctor, days] => Request::Grant {
                doctor: doctor.into(),
                days: days.parse()?,
                habits: true,
                cycles: true,
            },
            ["/revoke", doctor] => Request::Revoke {
                doctor: doctor.into(),
            },
            ["/deactivate"] => Request::Deactivate,
            _ => Request::Say { text: line.clone() },
        };
        match client.request(&request).await? {
            Response::Reply { text, hotline } => {
                println!("{text}");
                if let Some(h) = hotline {
                    println!("〔安心專線 {h}｜聯絡人員〕");
                }
            }
            Response::Habits(list) => list
                .iter()
                .for_each(|h| println!("{}  {}（到期 {}）", h.id, h.statement, h.expires_at)),
            Response::Done => println!("完成。"),
            Response::Error(e) => println!("無法完成：{e}"),
            _ => println!("unexpected response"),
        }
    }
    client.close().await;
    Ok(())
}
