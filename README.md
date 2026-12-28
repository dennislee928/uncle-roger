# Uncle Roger — Local Action Model for Psychiatric Patient Interaction

> **研究原型，僅供合成資料使用。** 本專案不是醫療器材，未經臨床、法律或倫理審查，不可用於真實病人，不能取代專業診療。
> 有立即危險請撥 119；臺灣安心專線 1925。
>
> Research prototype for synthetic data only. Not a medical device and not clinically validated. Do not use with real patients.

## 實作現況

Rust 端到端原型的完成項目、限制與執行方式見 [contracts/PHASES.md](contracts/PHASES.md)，威脅模型見 [contracts/threat-model.md](contracts/threat-model.md)。下列設計說明包含尚未實作或尚未驗證的部分。

## 系統架構
系統組成與資料流如圖 1。

![系統架構與信任邊界](docs/images/architecture.png)

圖 1　系統架構與信任邊界

| 組成 | 位置 | 主要責任 | 能否讀取明文 |
| --- | --- | --- | --- |
| 病人端應用程式 | 個人裝置 | 密語處理、加解密、同意設定 | 能 |
| 外層資安閘道 | 醫院隔離區（DMZ） | 防火牆、WAF、速率限制、連線異常偵測 | 不能 |
| 院內節點 | 診間或病房電腦 | 解密、人工智慧閘道、代理、稽核 | 僅限會話期間；危機摘要另行加密保存 |
| 管理平面 | 各院區 | 簽章後的政策與模型版本 | 不能 |

端到端加密的兩端為病人裝置與院內節點，中繼服務只能看見密文。各節點持有獨立金鑰；以臺灣某院區與紐約某醫院各設一個節點為例，兩地不交換對話、檔案或病人代號。此為模擬情境，並非既有合作。

病人端應用程式：<https://github.com/Jest-Test-Team/Snow-talk>

## 密語與身分設計

自訂文字的強度因人而異，手機後三碼亦僅有一千種可能，不能單獨視為安全金鑰。因此設計如下：

1. 密語不離開裝置。 裝置以 Argon2id 增加猜測成本，並以 OPAQUE 協定向節點證明持有密語，節點不會取得密語本身。設定時檢查強度，登入時限制嘗試次數。
2. 代號與個資無關。 節點為每位病人產生隨機代號。美國 HIPAA 去識別規定將電話號碼列為識別資料，且重新識別代碼不得由個人資訊衍生，故手機後三碼僅在裝置上參與運算，不傳送、不儲存。
3. 檔案由病人解鎖。 個人檔案以隨機金鑰加密，該金鑰須由密語解開，節點僅於會話期間暫存，結束後清除。
4. 聯絡方式另行封存。 病人預留的聯絡方式以獨立金鑰加密，與密語及對話檔案分開，僅能由危機流程解封。
5. 同意才分享。 病人可授權醫師閱讀指定內容並設定期限；撤回後停止後續存取。

密語無法重設。遺失時舊檔案無法復原；疑似外洩時，病人可停用舊代號並重新建檔。系統於設定時明確告知。由於檔案會長期累積，本研究稱其為「假名化」，不宣稱絕對匿名。

## 分層閘道與危機通報

外層閘道依零信任原則，檢查憑證、訊框長度、頻率與連線行為。

節點內人工智慧閘道在解密後、代理處理前後各檢查一次，涵蓋提示注入與過度代理權限等風險。惡意指令可能藏於外部資料，所有輸入均視為不可信。

危機偵測由規則與模型並行，任一方判定有風險即進入流程（圖 2），代理不得關閉或改寫判定：

![危機分級與聯絡方式解封流程](docs/images/crisis-flow.png)

圖 2　危機分級與聯絡方式解封流程

1. 啟用前同意。 病人安裝 Snow-talk 後、首次使用前，須閱讀並同意服務契約，且預留聯絡方式。契約以淺白文字，單獨說明何種情況會解密、由誰讀取及如何停用；不同意者不啟用服務，並提供其他求助管道。
2. 疑似風險：代理先行溝通。 代理依臨床人員審閱的問句，確認病人狀況與當下安全，畫面同時保留 1925 安心專線及聯絡人員按鈕。風險升高即進入下一級；逾設定時間無回應，則由值班人員依代號與必要摘要，判斷是否啟動解封。
3. 明確風險：解密並通知。 人工智慧閘道發出經簽章的危機事件，立即通知值班人員並啟動解封；人員完成身分驗證後，即可讀取聯絡方式。人員僅取得聯絡方式與必要摘要，不取得完整對話；每次解封均留下稽核紀錄、告知病人並事後覆核。

解封金鑰由節點的硬體安全元件或等效機制保管，須有危機事件與值班人員身分驗證才能使用。保留例外存取的金鑰會增加攻擊面，因此解封範圍只限聯絡方式，不及於對話與檔案。契約中亦不得宣稱完全匿名。自殺防治通報由醫事人員依法判斷；契約效力、同意的自主性與通報界線，將請臨床及法律專業者檢視。

## 以認知行為治療為骨架的代理架構

架構依據。 認知行為治療將困擾拆解為情境、想法、情緒、身體感受與行為的相互影響，並由雙方共同檢驗想法、嘗試行動。本研究以此作為代理共用的資料結構與分工依據（圖 3）：

| CBT 環節 | 負責代理 | 模型負責 | 程式限制 |
| --- | --- | --- | --- |
| 情緒檢核 | 情緒紀錄 | 將敘述整理為五項要素 | 病人確認後才採用 |
| 設定議題 | 管理代理 | 提出一個候選議題 | 由病人選擇 |
| 檢視想法 | 想法整理 | 以開放式提問引導 | 每次一問，不判定對錯 |
| 行為活化 | 活動與習慣 | 建議一個小步驟 | 限已審閱內容，記錄前後心情 |
| 回顧與回饋 | 管理代理、就診摘要 | 整理本次收穫 | 病人同意後才分享 |

管理代理。 依上表順序推進，並以病人確認的要素決定分派：有具體想法時進入想法整理，活動減少時進入行為活化；情緒強度過高時不做認知練習，改為安撫並提供人員協助。下次會話先回顧上次的小步驟，再調整習慣檔案，「慢慢學會」即指此循環，而非重新訓練模型。順序、權限與停止條件由程式控制，子代理不直接互相對話。

代理規格。 每個代理以機器可讀的規格，定義對應的 CBT 環節、輸入輸出結構、可用工具、禁止事項與停止條件，不符者退回。需求未被涵蓋時，僅能以核可範本產生單次有效的暫時代理。核心信念、創傷及暴露練習不在範圍內；疑似妄想內容不予辯論，轉由人員處理。

![認知行為治療環節與代理架構](docs/images/cbt-agents.png)

圖 3　認知行為治療環節與代理架構

驅動模型。 CBT-Bench 顯示，語言模型熟悉相關知識，但分析病人認知結構及產生有效回應的能力仍不足；亦可能出現污名化回應。因此模型只執行上表的小型任務，不自行擬定治療策略。各代理共用一個地端模型，初步以國內研發的 TAIDE 為候選，並與至少一個開放權重模型比較五項要素擷取、提問品質及延遲，再以 vLLM 或同類工具部署。

開發期管理。 擬以開源工具 Orca 協調多個程式開發代理，依規格平行實作與測試，由本人審查合併。Orca 不部署於院內節點，亦不接觸病人資料。

## 早期原型（Python，2024 設計）

`app/`、`tests/test_*.py` 與 `workflow_beta.json` 是早期概念原型，保留作為設計沿革。其中的評估分類沒有經過訓練或臨床驗證。設定外部 API 金鑰後，內容會送往該服務，請勿輸入真實病人資料。

A runnable **Python/FastAPI backend** implementing the four modules from the project
design, following the **n8n workflow topology (`workflow_beta.json`)** as the Python
call graph:

```
Webhook /audio-input
  -> Speech Recognition (Wav2Vec2) -> NLP Processing (spaCy)
  -> Image Generation (TinyTrope/Stable Diffusion HTTP)
       -> satisfaction gate (refine loop back to Image Generation)
  -> Data Analysis & Classification (XGBoost primary / SVM/rule fallback)
       -> optional Qiskit QSVM/QNN (QUANTUM_ENABLED)
  -> Personalized Summary (OpenAI GPT)
       -> AES-256 encrypted storage (SQLite default / PostgreSQL)
  -> optional Insight Bot (LangChain, Anthropic/Ollama, Redis/Postgres memory)
```

Three consent gates ("If patient agreed" x3) are configurable boolean flags
(`PATIENT_CONSENT_1/2/3`) that branch the workflow.

### Repository layout

```
app/                 FastAPI application
  main.py            app factory + route mounting + DB init
  routers/
    audio.py         POST /audio-input  (webhook: STT + NLP)
    image.py         POST /image/generate, POST /image/refine
    analysis.py      POST /analysis     (multimodal classification)
    summary.py       POST /summary      (GPT summary + storage)
  services/
    stt.py           Wav2Vec2 speech-to-text (facebook/wav2vec2-large-960h)
    nlp.py           spaCy entity/keyword extraction
    image_gen.py     HTTP client to text-to-image API (configurable base URL)
    classifier.py    XGBoost primary / rule fallback; optional Qiskit
    summarizer.py    OpenAI GPT summary with template fallback
    storage.py       encrypted SQLite (default) / PostgreSQL storage
    quantum.py       optional Qiskit QSVM/QNN behind QUANTUM_ENABLED
    insight_bot.py   optional LangChain agent (Anthropic/Ollama)
  core/
    config.py        Pydantic Settings from env vars
    security.py      AES-256-GCM encryption helpers
  db/
    models.py        SQLAlchemy models (transcript, keywords, image,
                     assessment, summary, patient_consent, quantum_results)
    session.py       DB session factory (SQLite default, PostgreSQL optional)
tests/               pytest unit tests for every service + routers
.env.example         env var template (no real secrets)
requirements.txt     Python dependencies
Dockerfile           container build
```

### All responses

Every endpoint returns a consistent JSON envelope:

```json
{ "ok": true, "data": { ... }, "error": null }
```

### Quick start

### 1. Create a virtual environment and install dependencies

```bash
python3 -m venv .venv
source .venv/bin/activate
pip install --upgrade pip
pip install -r requirements.txt
python -m spacy download en_core_web_sm
```

### 2. Configure the environment

```bash
cp .env.example .env
# Edit .env - set consent gates, API keys, DATABASE_URL, etc.
# Placeholder keys in .env.example are DEMO ONLY - not real credentials.
```

At minimum set the consent gates you want to exercise:

```
PATIENT_CONSENT_1=true   # voice input / STT
PATIENT_CONSENT_2=true   # data analysis / classification
PATIENT_CONSENT_3=true   # summary generation & storage
```

Generate a stable encryption key (required so encrypted data survives restarts):

```bash
python -c "from app.core.security import generate_key; print(generate_key())"
# set the printed value as ENCRYPTION_KEY in .env
```

### 3. Run the server

```bash
source .venv/bin/activate
uvicorn app.main:app --reload --port 8000
# or: python -m app.main   (exposes the module-level `app`)
```

Open `http://localhost:8000/health` and `http://localhost:8000/` for the API index.
Interactive docs are at `http://localhost:8000/docs`.

### 4. Run the tests

```bash
source .venv/bin/activate
pytest
```

All tests run offline with faked external services; no model downloads or network
calls are required.

### API reference

### POST /audio-input  (webhook trigger)
Multipart form: `session_id`, `audio` (WAV file) or `audio_base64`, `patient_consent`.

Gate: requires `PATIENT_CONSENT_1` (or `patient_consent=true`).

Transcribes with Wav2Vec2, extracts keywords with spaCy, returns:

```json
{ "ok": true, "data": {
    "session_id": "...",
    "transcript": "...",
    "keywords": [{"text": "...", "label": "..."}],
    "stt_demo": false,
    "stt_note": null
  }, "error": null }
```

### POST /image/generate
Form: `session_id`, `prompt`. Sends the prompt to the configured text-to-image API
(`IMAGE_API_BASE_URL`, default `http://127.0.0.1:7860`). If the API is
unreachable a clearly-marked demo image URL is returned.

### POST /image/refine
Form: `session_id`, `prompt`, `feedback`, `satisfied` (bool).

Voice-feedback phrases ("make it brighter", "blue background", …) are mapped to
prompt modifiers and the image is regenerated — the satisfaction-gate loop back
to Image Generation. When `satisfied=true` the gate passes and the workflow
proceeds to classification.

### POST /analysis
Form: `session_id`, `transcript`, `image_prompt`, `iterations`, `use_quantum`.

Gate: requires `PATIENT_CONSENT_2`. Combines voice + image features and classifies
with XGBoost (primary) / rule-based fallback. Result includes `level`
(low/moderate/high), `label`, `probability`, and `model_used`. When
`QUANTUM_ENABLED=true` and `use_quantum=true`, an optional Qiskit QSVM/QNN
assessment is added.

### POST /summary
Form: `session_id`, `assessment` (JSON or text), `transcript`, `keywords` (JSON).

Gate: requires `PATIENT_CONSENT_3`. Generates a personalized summary via the OpenAI
API (template-based fallback when unconfigured), AES-256 encrypts it, and stores it
in the database.

### GET /health, GET /
Liveness check and API index (lists endpoints, consent-gate state, feature flags).

### Configuration

| Variable | Default | Description |
|---|---|---|
| `DATABASE_URL` | `sqlite:///./uncle_roger.db` | SQLite (default) or PostgreSQL connection string |
| `ENCRYPTION_KEY` | (generated at runtime) | Base64-encoded 32-byte AES-256 key |
| `PATIENT_CONSENT_1/2/3` | `false` | The three "If patient agreed" consent gates |
| `QUANTUM_ENABLED` | `false` | Enable optional IBM Qiskit QSVM/QNN |
| `QUANTUM_WAIT_SECONDS` | `5` | Simulated quantum-lab wait (real n8n flow: 5 h) |
| `INSIGHT_BOT_ENABLED` | `false` | Enable optional LangChain Insight Bot |
| `IMAGE_API_BASE_URL` | `http://127.0.0.1:7860` | Text-to-image API base URL |
| `STT_MODEL` | `facebook/wav2vec2-large-960h` | Wav2Vec2 model |
| `SPACY_MODEL` | `en_core_web_sm` | spaCy model |
| `OPENAI_MODEL` | `gpt-4o-mini` | OpenAI summary model |

See `.env.example` for the full template.

### Graceful degradation

External services (TinyTrope image API, OpenAI, Qiskit, LangChain LLM backends) are
optional. When unavailable or unconfigured the corresponding service returns a
clearly-marked demo/fallback result and a `note` explaining the degradation — the
request never crashes. All heavy ML imports are lazy and wrapped in try/except.

### Encryption

Sensitive patient fields (transcript, keywords, assessment result, summary) are
AES-256-GCM encrypted before storage via `app.core.security`. Set a stable
`ENCRYPTION_KEY` in production; a random key is generated at runtime for demos
(data will not be decryptable across restarts without a stable key).

### Docker

```bash
docker build -t uncle-roger .
docker run -p 8000:8000 --env-file .env uncle-roger
```

---
Author: Peichen Lee
