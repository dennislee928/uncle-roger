# 介面契約 v0.2

## 傳輸
- WebSocket binary，每則剛好 4096 bytes（`snow-proto` 訊框）。部署時為 `wss://` 加雙向 TLS。
- 節點向閘道**主動外連** `/v1/node/{node_id}` 等待；病人端連 `/v1/patient/{node_id}`。病房不開放入站連接埠。
- `node_id`：1–64 個英數字或 `-`。每條節點連線只服務一位病人。
- 配對成功時送 `ServerMsg::PeerJoined`；之後只轉送 `ClientMsg::Relay` → `ServerMsg::Relay`，不解析內容。

## 端到端
- 握手與加密沿用 `snow-crypto`（commit/reveal ＋ Olm 雙棘輪）。病人端是 Initiator。
- 節點以長期 Ed25519 金鑰簽署握手紀錄雜湊（含 `node_id`），放在 `Inner::Ext{0x5552}`。
  病人端用事先取得的公鑰驗章，**通過前不送任何內容**。
- 應用層訊息是 `Inner::Ext{0x5553}`，內容為 `app.rs` 的 `Request`／`Response`。
- 登入前只接受註冊與登入；`Say` 一律先經節點內容檢查再到代理。

## 院內管理介面與政策
- 值班介面（節點開啟，mTLS：admin CA 簽節點、staff CA 簽值班端）：節點先送 `{node_id, nonce}`，
  值班端回一行 JSON（`list`，或帶簽章的 `ack`／`escalate`／`unseal`／`followup`）。型別見 `src/admin.rs`。
  動作簽兩次：`staff_digest(動作, 編號, 值班, 理由)` 供稽核；`session_digest(nonce, …)` 防重放。
- 政策（閘道節點埠 `/v1/policy/<node-id>`）：節點送目前版本，閘道回簽章政策檔，節點驗章套用後再回報版本。
- 通知 webhook：`POST {node_id, event_id, kind, level}`。
