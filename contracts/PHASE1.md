# 階段 0–1 結果

## 執行
```
(cd node && cargo run -q -- keygen node.key)        # 印出節點公鑰；node.key 已被 gitignore
(cd gateway && cargo run -q -- dev)                      # 127.0.0.1:8700
(cd node && cargo run -q -- run ws://127.0.0.1:8700 ward-a node.key)
(cd client && cargo run -q -- ws://127.0.0.1:8700 ward-a <公鑰>)
```
測試：四個資料夾各跑 `cargo test`；記憶體檢查跑 `gateway/scripts/memcheck.sh`。

## 沿用 Snow-talk（commit 83aadcf，Apache-2.0）
- `snow-proto`：4096 bytes 訊框、`ClientMsg`／`ServerMsg`、`PeerEnvelope`、`Inner` 補齊。
- `snow-crypto`：commit/reveal 握手、vodozemac Olm 雙棘輪。
- 未沿用：配對器、Cloudflare 中繼、PoW、代幣、SAS 人工比對（改為節點簽章）、閱後即焚、Tor/ECH。

## 已知限制
- 沒有 TLS（`ws://`）；內容有端到端加密，但中繼位址、node_id 與流量時序可見。
- 任何人都能向中繼註冊為節點或病人（無法冒充節點，但可阻斷服務）；沒有速率限制。
- 病人端沒有身分驗證；節點公鑰須事先人工取得。
- Olm v1 的 MAC 截短為 8 bytes；無後量子保護。
- 病人端與節點的明文字串未歸零清除；節點金鑰是檔案，不是硬體金鑰庫。
- 記憶體檢查是單次快照，只搜 UTF-8 明文。

> 本文件記錄階段 0–1 完成時的狀態；目前的指令與限制見 `PHASES.md`。
