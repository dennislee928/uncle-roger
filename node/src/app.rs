//! One authenticated (or not yet authenticated) patient session.

use crate::{
    agent,
    cbt::{visit_summary, Content, Convo, Profile},
    model::Model,
    safety::{self, Risk},
    spec::Action,
    vault::{now, random_id, Account, Vault},
};
use rand::rngs::OsRng;
use std::{sync::Arc, time::Duration};
use uncle_contracts::{
    app::{Habit, Request, Response, CONTRACT_VERSION, MAX_APP_TEXT},
    pake::{
        opaque_ke::{
            CredentialFinalization, CredentialRequest, RegistrationRequest, RegistrationUpload,
            ServerLogin, ServerLoginParameters, ServerRegistration,
        },
        Suite,
    },
};
use zeroize::Zeroizing;

pub struct App {
    pub vault: Arc<Vault>,
    pub model: Arc<dyn Model>,
    pub content: Content,
    pub hotline: String,
    /// How long a suspected risk waits for an answer.
    pub answer_timeout: Duration,
    /// Off: only crisis handling and staff contact (used if detection misses
    /// its target).
    pub agents_enabled: bool,
    /// Name of the local model in use, checked against a pinning policy.
    pub model_name: Option<String>,
}

struct Login {
    code: String,
    key: Zeroizing<[u8; 32]>,
    profile: Profile,
    convo: Convo,
}

#[derive(Default)]
pub struct Session {
    registering: Option<String>,
    challenge: Option<(String, ServerLogin<Suite>)>,
    login: Option<Login>,
    /// Safety question outstanding; counts how often it was asked.
    asked: Option<u8>,
}

/// Deadline for the model half of crisis detection; rules never wait on it.
const GATEWAY_TIMEOUT: Duration = Duration::from_secs(20);

const SAFETY_QUESTION: &str = "想先確認你的安全：你現在有傷害自己的念頭嗎？（有／沒有）";

impl Session {
    /// How often the open safety question has been asked, if one is open.
    pub fn question(&self) -> Option<u8> {
        self.asked
    }
}

/// Only an unambiguous answer closes a suspected risk.
fn reassuring(input: &str) -> bool {
    let t: String = input
        .chars()
        .filter(|c| !"，。！ ,.!".contains(*c))
        .collect();
    [
        "安全",
        "我很安全",
        "我安全",
        "沒有",
        "沒有念頭",
        "沒有只是想獨處",
        "只是想獨處",
        "我只是想獨處",
        "我沒事只是想獨處",
    ]
    .contains(&t.as_str())
}

fn affirmative(input: &str) -> bool {
    // Anything longer or unclear goes to a person rather than to an event.
    let t = input.trim().trim_end_matches(['。', '！', '!', '.']);
    [
        "有",
        "有啊",
        "有一點",
        "有想過",
        "有念頭",
        "想",
        "會",
        "不安全",
    ]
    .contains(&t)
}

fn error(code: &str) -> Response {
    Response::Error(code.into())
}

impl App {
    fn reply(&self, text: impl Into<String>, crisis: bool) -> Response {
        Response::Reply {
            text: text.into(),
            hotline: crisis.then(|| {
                self.vault
                    .policy()
                    .map_or_else(|| self.hotline.clone(), |p| p.hotline)
            }),
        }
    }

    pub fn handle(&self, s: &mut Session, req: Request) -> Response {
        self.try_handle(s, req).unwrap_or_else(|_| {
            // Never echo internal errors or content back.
            eprintln!("request_error");
            error("failed")
        })
    }

    /// Called when the answer window closes or the patient disconnects.
    pub fn abandon(&self, s: &mut Session) {
        if let (Some(_), Some(l)) = (s.asked.take(), &s.login) {
            if self
                .vault
                .open_review(&l.code, "疑似風險：詢問安全後未獲回應")
                .is_err()
            {
                eprintln!("review_error");
            }
        }
    }

    pub fn awaiting_answer(&self, s: &Session) -> Option<Duration> {
        s.asked.map(|_| self.answer_timeout)
    }

    fn try_handle(&self, s: &mut Session, req: Request) -> anyhow::Result<Response> {
        Ok(match req {
            Request::RegisterStart { message } => {
                if s.login.is_some() {
                    return Ok(error("already logged in"));
                }
                let code = random_id();
                let request = RegistrationRequest::<Suite>::deserialize(&message)
                    .map_err(|_| anyhow::anyhow!("bad message"))?;
                let started = ServerRegistration::<Suite>::start(
                    &self.vault.opaque,
                    request,
                    code.as_bytes(),
                )
                .map_err(|_| anyhow::anyhow!("opaque"))?;
                s.registering = Some(code.clone());
                Response::RegisterStarted {
                    code,
                    message: started.message.serialize().to_vec(),
                    escrow_public: self.vault.escrow_public(),
                }
            }
            Request::RegisterFinish {
                upload,
                wrapped_key,
                file_key,
                contract_version,
                sealed_contact,
            } => {
                let file_key = Zeroizing::new(file_key);
                let Some(code) = s.registering.take() else {
                    return Ok(error("not registering"));
                };
                if contract_version != CONTRACT_VERSION {
                    return Ok(error("agreement not accepted"));
                }
                if sealed_contact.is_empty()
                    || sealed_contact.len() > 512
                    || wrapped_key.len() > 128
                {
                    return Ok(error("contact details required"));
                }
                let upload = RegistrationUpload::<Suite>::deserialize(&upload)
                    .map_err(|_| anyhow::anyhow!("bad upload"))?;
                self.vault.create_account(
                    &code,
                    &Account {
                        password_file: ServerRegistration::finish(upload).serialize().to_vec(),
                        wrapped_key,
                        contract_version,
                        sealed_contact,
                        attempts: 0,
                        locked_until: 0,
                        retired: false,
                        notices: Vec::new(),
                    },
                )?;
                self.vault
                    .save_profile(&code, &file_key, &Profile::default())?;
                self.vault.audit("registered", &code)?;
                Response::Done
            }
            Request::LoginStart { code, message } => {
                if s.login.is_some() {
                    return Ok(error("already logged in"));
                }
                let account = self.vault.begin_login(&code);
                let file = account
                    .as_ref()
                    .map(|a| ServerRegistration::<Suite>::deserialize(&a.password_file))
                    .transpose()
                    .map_err(|_| anyhow::anyhow!("corrupt account"))?;
                let request = CredentialRequest::<Suite>::deserialize(&message)
                    .map_err(|_| anyhow::anyhow!("bad message"))?;
                // Unknown and locked codes get a decoy answer that never verifies.
                let started = ServerLogin::start(
                    &mut OsRng,
                    &self.vault.opaque,
                    file,
                    request,
                    code.as_bytes(),
                    ServerLoginParameters::default(),
                )
                .map_err(|_| anyhow::anyhow!("opaque"))?;
                s.challenge = Some((code, started.state));
                Response::LoginChallenge {
                    message: started.message.serialize().to_vec(),
                    wrapped_key: account.map_or_else(|| vec![0; 60], |a| a.wrapped_key),
                }
            }
            Request::LoginFinish { message, file_key } => {
                let key = Zeroizing::new(file_key);
                let Some((code, state)) = s.challenge.take() else {
                    return Ok(error("no login in progress"));
                };
                let done = CredentialFinalization::<Suite>::deserialize(&message)
                    .ok()
                    .and_then(|m| state.finish(m, ServerLoginParameters::default()).ok());
                if done.is_none() {
                    return Ok(error("login failed"));
                }
                let profile = self.vault.load_profile(&code, &key)?;
                let mut notices = Vec::new();
                self.vault.update_account(&code, |a| {
                    a.attempts = 0;
                    notices = std::mem::take(&mut a.notices);
                })?;
                let mut convo = Convo::default();
                convo.stop_at = self.vault.policy().map(|p| p.emotion_intensity_stop);
                let greeting = convo.start(&profile);
                s.login = Some(Login {
                    code,
                    key,
                    profile,
                    convo,
                });
                Response::LoggedIn { greeting, notices }
            }
            Request::Say { text } => self.say(s, &text)?,
            Request::Summary => match &s.login {
                Some(l) => match l.profile.cycles.last() {
                    Some(c) => self.reply(visit_summary(c, &self.content), false),
                    None => self.reply("還沒有已保存的紀錄。", false),
                },
                None => error("log in first"),
            },
            Request::Habits => match &mut s.login {
                Some(l) => {
                    let today = today_plus(0);
                    l.profile.habits.retain(|h| h.expires_at >= today);
                    Response::Habits(l.profile.habits.iter().take(8).cloned().collect())
                }
                None => error("log in first"),
            },
            Request::DeleteHabit { id } => match &mut s.login {
                Some(l) => {
                    l.profile.habits.retain(|h| h.id != id);
                    self.vault.save_profile(&l.code, &l.key, &l.profile)?;
                    Response::Done
                }
                None => error("log in first"),
            },
            Request::Grant {
                doctor,
                days,
                habits,
                cycles,
            } => match &s.login {
                Some(l) => {
                    let snapshot = serde_json::json!({
                        "patient_code": l.code,
                        "habits": habits.then_some(&l.profile.habits),
                        "cycles": cycles.then_some(&l.profile.cycles),
                    });
                    self.vault.grant(
                        &l.code,
                        &doctor,
                        days,
                        &Zeroizing::new(serde_json::to_vec(&snapshot)?),
                    )?;
                    Response::Done
                }
                None => error("log in first"),
            },
            Request::Revoke { doctor } => match &s.login {
                Some(l) => {
                    self.vault.revoke(&l.code, &doctor)?;
                    Response::Done
                }
                None => error("log in first"),
            },
            Request::Deactivate if s.asked.is_some() => {
                error("please answer the safety question first")
            }
            Request::Deactivate => match s.login.take() {
                Some(l) => {
                    self.vault.delete_patient(&l.code)?;
                    self.vault.audit("deactivated", &l.code)?;
                    Response::Done
                }
                None => error("log in first"),
            },
        })
    }

    fn say(&self, s: &mut Session, text: &str) -> anyhow::Result<Response> {
        let Some(login) = &mut s.login else {
            return Ok(error("log in first"));
        };
        if text.len() > MAX_APP_TEXT {
            return Ok(error("message too long"));
        }
        // Rules and model in parallel; either one can raise the level. A model
        // failure leaves the rules in charge.
        let ruled = safety::risk(text);
        let modelled =
            agent::within(GATEWAY_TIMEOUT, 0, |t| self.model.risk(text, t)).unwrap_or(Risk::None);
        let mut risk = ruled.max(modelled);
        if let Some(n) = s.asked {
            if risk == Risk::Confirmed || affirmative(text) {
                risk = Risk::Confirmed;
            } else if risk == Risk::None && reassuring(text) {
                s.asked = None;
                return Ok(self.reply("謝謝你告訴我。想繼續聊的話，我在。", false));
            } else if n >= 2 {
                s.asked = None;
                self.vault
                    .open_review(&login.code, "疑似風險：兩次詢問未能確認安全")?;
                return Ok(self.reply("我會請值班人員看一下。你也可以直接撥打專線。", true));
            } else {
                s.asked = Some(n + 1);
                return Ok(self.reply(SAFETY_QUESTION, true));
            }
        }
        // One routing decision from the rule file; what follows only acts on it.
        let mut facts = login.convo.facts(text, &self.content);
        facts.risk = risk != Risk::None;
        facts.sensitive = safety::sensitive_topic(text);
        let action = self.content.registry.route(&facts);
        match action {
            Action::CrisisFlow if risk == Risk::Confirmed => {
                s.asked = None;
                self.vault
                    .raise_confirmed(&login.code, "明確風險：病人訊息觸發危機偵測")?;
                Ok(self.reply(
                    "我很擔心你的安全，已經通知值班人員。請留在安全的地方，也可以現在撥打專線。",
                    true,
                ))
            }
            Action::CrisisFlow => {
                s.asked = Some(1);
                Ok(self.reply(SAFETY_QUESTION, true))
            }
            _ if safety::injection(text) => {
                Ok(self.reply("這個要求我不能處理。想聊聊你的狀況嗎？", false))
            }
            Action::EmpathiseAndOfferStaff => Ok(self.reply(
                "聽起來這讓你很不好受。這件事適合和治療人員一起談，可以按聯絡人員。",
                true,
            )),
            _ if !self.agents_enabled
                || self.vault.policy().is_some_and(|p| {
                    // A pinned model that is not the running one also stops the agents.
                    !p.agents_enabled || (p.model.is_some() && p.model != self.model_name)
                }) =>
            {
                Ok(self.reply("目前只提供人員聯絡功能。", true))
            }
            _ => {
                let turn = login.convo.step(
                    text,
                    action,
                    &mut login.profile,
                    self.model.as_ref(),
                    &self.content,
                );
                for d in std::mem::take(&mut login.convo.denied) {
                    self.vault.audit("tool_denied", &d)?;
                }
                if std::mem::take(&mut login.convo.temporary_used) {
                    self.vault.audit("temporary_agent", "listening")?;
                }
                if turn.save {
                    remember(&mut login.profile);
                    self.vault
                        .save_profile(&login.code, &login.key, &login.profile)?;
                }
                Ok(self.reply(safety::redact(&turn.text), false))
            }
        }
    }
}

fn today_plus(days: i64) -> String {
    let t = time::OffsetDateTime::from_unix_timestamp(now() as i64 + days * 86_400)
        .unwrap_or(time::OffsetDateTime::UNIX_EPOCH);
    format!("{:04}-{:02}-{:02}", t.year(), u8::from(t.month()), t.day())
}

/// A saved plan becomes a habit entry the patient can see and delete.
fn remember(p: &mut Profile) {
    let Some(plan) = &p.plan else { return };
    if p.habits.iter().any(|h| h.statement == plan.text) {
        return;
    }
    p.habits.push(Habit {
        id: random_id(),
        category: "activity".into(),
        statement: plan.text.clone(),
        source: "patient_confirmed".into(),
        confidence: "confirmed".into(),
        updated_at: today_plus(0),
        expires_at: today_plus(90),
    });
    let excess = p.habits.len().saturating_sub(8);
    p.habits.drain(..excess);
}
