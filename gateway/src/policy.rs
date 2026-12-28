//! Hands a ward node its signed policy file. The gateway holds no signing key,
//! so the worst it can do is withhold an update or offer an old one, which the
//! node refuses.

use futures_util::{SinkExt, StreamExt};
use std::{path::Path, time::Duration};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_tungstenite::{tungstenite::Message, WebSocketStream};
use uncle_contracts::snow_proto::FRAME_LEN;

/// The node sends the version it runs, gets the file, then reports again.
pub(crate) async fn serve<S>(
    ws: &mut WebSocketStream<S>,
    dir: &Path,
    node_id: &str,
) -> anyhow::Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    for round in 0..2 {
        let next = tokio::time::timeout(Duration::from_secs(10), ws.next()).await?;
        let Some(Ok(Message::Text(version))) = next else {
            break;
        };
        let version: u64 = version.as_str().parse()?;
        std::fs::write(dir.join(format!("{node_id}.applied")), version.to_string())?;
        if round == 0 {
            let file = std::fs::read(dir.join(format!("{node_id}.json"))).unwrap_or_default();
            anyhow::ensure!(file.len() <= FRAME_LEN, "policy file too large");
            ws.send(Message::Binary(file.into())).await?;
        }
    }
    let _ = ws.close(None).await;
    Ok(())
}
