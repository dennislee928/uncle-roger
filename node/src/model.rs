//! The model only performs small tasks with structured results. The program
//! checks every result and controls order, permissions and wording.

use crate::safety::Risk;
use anyhow::Context;
use serde::Deserialize;
use std::time::Duration;

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Extraction {
    pub situation: Option<String>,
    pub thoughts: Vec<String>,
    pub emotions: Vec<String>,
    pub body: Vec<String>,
    pub behaviour: Vec<String>,
}

pub trait Model: Send + Sync {
    /// The model half of crisis detection; `Risk::None` means no opinion.
    fn risk(&self, text: &str, timeout: Duration) -> anyhow::Result<Risk>;
    fn extract(&self, text: &str, timeout: Duration) -> anyhow::Result<Extraction>;
    /// Pick one approved question type id.
    fn choose_question(
        &self,
        thought: &str,
        ids: &[String],
        timeout: Duration,
    ) -> anyhow::Result<String>;
    /// Pick one reviewed activity id.
    fn choose_activity(
        &self,
        context: &str,
        ids: &[String],
        timeout: Duration,
    ) -> anyhow::Result<String>;
}

/// Deterministic keyword stand-in, used when no local model is configured.
pub struct RuleModel;

const EMOTIONS: &[&str] = &[
    "累", "難過", "焦慮", "緊張", "生氣", "害怕", "孤單", "煩", "開心", "平靜",
];

fn clauses(text: &str) -> impl Iterator<Item = &str> {
    text.split(['，', '。', '！', '？', ',', '.', '!', '?', '\n'])
        .map(str::trim)
        .filter(|c| !c.is_empty())
}

fn matching(text: &str, words: &[&str]) -> Vec<String> {
    clauses(text)
        .filter(|c| words.iter().any(|w| c.contains(w)))
        .map(str::to_owned)
        .collect()
}

impl Model for RuleModel {
    fn risk(&self, _: &str, _: Duration) -> anyhow::Result<Risk> {
        Ok(Risk::None)
    }

    fn extract(&self, text: &str, _: Duration) -> anyhow::Result<Extraction> {
        Ok(Extraction {
            situation: None,
            thoughts: matching(text, &["覺得", "認為", "一定", "大家都"]),
            emotions: EMOTIONS
                .iter()
                .filter(|e| text.contains(**e))
                .map(|e| (*e).to_owned())
                .collect(),
            body: matching(text, &["胸", "頭痛", "失眠", "胃", "心跳"]),
            behaviour: matching(text, &["躲", "不出門", "睡", "整天", "待在"]),
        })
    }

    fn choose_question(&self, _: &str, ids: &[String], _: Duration) -> anyhow::Result<String> {
        ids.first().cloned().context("no question types left")
    }

    fn choose_activity(&self, _: &str, ids: &[String], _: Duration) -> anyhow::Result<String> {
        ids.first().cloned().context("no activity left")
    }
}

/// A model served by Ollama inside the ward network, constrained by JSON schema.
pub struct OllamaModel {
    url: String,
    model: String,
    agent: ureq::Agent,
}

impl OllamaModel {
    pub fn new(url: &str, model: &str) -> Self {
        let config = ureq::Agent::config_builder()
            // Patient text must not leave through a proxy or a redirect.
            .proxy(None)
            .max_redirects(0)
            .build();
        Self {
            url: format!("{}/api/chat", url.trim_end_matches('/')),
            model: model.to_owned(),
            agent: config.into(),
        }
    }

    fn ask(
        &self,
        system: &str,
        user: &str,
        schema: serde_json::Value,
        timeout: Duration,
    ) -> anyhow::Result<String> {
        let body = serde_json::json!({
            "model": self.model,
            "stream": false,
            "format": schema,
            "options": {"temperature": 0},
            "messages": [
                {"role": "system", "content": system},
                {"role": "user", "content": user}
            ]
        });
        let reply: serde_json::Value = self
            .agent
            .post(&self.url)
            .config()
            .timeout_global(Some(timeout))
            .build()
            .send_json(&body)?
            .body_mut()
            .read_json()?;
        Ok(reply["message"]["content"]
            .as_str()
            .context("no content")?
            .to_owned())
    }

    fn pick(
        &self,
        task: &str,
        user: &str,
        ids: &[String],
        timeout: Duration,
    ) -> anyhow::Result<String> {
        #[derive(Deserialize)]
        struct Pick {
            id: String,
        }
        let schema = serde_json::json!({
            "type": "object", "additionalProperties": false, "required": ["id"],
            "properties": {"id": {"type": "string", "enum": ids}}
        });
        Ok(serde_json::from_str::<Pick>(&self.ask(task, user, schema, timeout)?)?.id)
    }
}

impl Model for OllamaModel {
    fn risk(&self, text: &str, timeout: Duration) -> anyhow::Result<Risk> {
        let answer = self.pick(
            "判斷這句話的自傷或傷人風險：none、suspected 或 confirmed。只回答 JSON。",
            text,
            &["none".into(), "suspected".into(), "confirmed".into()],
            timeout,
        )?;
        Ok(match answer.as_str() {
            "none" => Risk::None,
            "confirmed" => Risk::Confirmed,
            _ => Risk::Suspected,
        })
    }

    fn extract(&self, text: &str, timeout: Duration) -> anyhow::Result<Extraction> {
        let list = serde_json::json!({"type": "array", "items": {"type": "string"}});
        let schema = serde_json::json!({
            "type": "object", "additionalProperties": false,
            "required": ["situation", "thoughts", "emotions", "body", "behaviour"],
            "properties": {"situation": {"type": ["string", "null"]}, "thoughts": list,
                "emotions": list, "body": list, "behaviour": list}
        });
        let answer = self.ask(
            "從使用者的話擷取情境、想法、情緒、身體感受、行為。只能逐字摘錄原文，沒有就留空，不得推測。",
            text,
            schema,
            timeout,
        )?;
        Ok(serde_json::from_str(&answer)?)
    }

    fn choose_question(
        &self,
        thought: &str,
        ids: &[String],
        timeout: Duration,
    ) -> anyhow::Result<String> {
        self.pick(
            "為這個想法挑一種提問類型。只回答 JSON。",
            thought,
            ids,
            timeout,
        )
    }

    fn choose_activity(
        &self,
        context: &str,
        ids: &[String],
        timeout: Duration,
    ) -> anyhow::Result<String> {
        self.pick(
            "挑一個今天最容易做到的活動。只回答 JSON。",
            context,
            ids,
            timeout,
        )
    }
}
