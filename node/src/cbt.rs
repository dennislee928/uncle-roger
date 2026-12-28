//! The CBT session state machine. Transitions, thresholds, limits and wording
//! belong to the program; the model only fills the small slots.

use crate::{
    agent::{Run, Sources},
    model::{Extraction, Model},
    safety,
    spec::{Action, Facts, Registry, Temporary},
};
use serde::{Deserialize, Serialize};
use uncle_contracts::app::Habit;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Proposed,
    Confirmed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Text {
    pub text: String,
    pub status: Status,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Thought {
    pub text: String,
    pub belief_0_10: u8,
    pub status: Status,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Emotion {
    pub name: String,
    pub intensity_0_10: u8,
    pub status: Status,
}

/// Matches `contracts/schemas/cycle.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Cycle {
    pub cycle_id: String,
    pub situation: Option<Text>,
    pub thoughts: Vec<Thought>,
    pub emotions: Vec<Emotion>,
    pub body: Vec<Text>,
    pub behaviour: Vec<Text>,
    pub agenda: Option<String>,
    pub action_plan: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Plan {
    pub activity: String,
    pub text: String,
    pub mood_before: u8,
    #[serde(default)]
    pub mood_after: Option<u8>,
}

/// Everything kept about a patient, encrypted with their file key.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Profile {
    pub habits: Vec<Habit>,
    pub cycles: Vec<Cycle>,
    pub plan: Option<Plan>,
    /// Activity ids by number of times they were planned but not done.
    pub missed: std::collections::BTreeMap<String, u8>,
}

#[derive(Debug, Deserialize)]
pub struct Activity {
    pub id: String,
    pub title: String,
    pub minutes: u8,
}

#[derive(Debug, Deserialize)]
pub struct Library {
    pub content_reviewed_by: Option<String>,
    pub activities: Vec<Activity>,
}

#[derive(Debug, Deserialize)]
struct QuestionType {
    id: String,
    example: String,
}

#[derive(Debug, Deserialize)]
struct Questions {
    max_consecutive_questions: usize,
    types: Vec<QuestionType>,
}

/// Contract files compiled into the node, so rules and code can't drift apart.
pub struct Content {
    pub library: Library,
    questions: Questions,
    pub registry: Registry,
}

impl Content {
    pub fn load() -> anyhow::Result<Self> {
        Ok(Self {
            library: serde_json::from_str(include_str!("../content/activities.json"))?,
            questions: serde_yaml_ng::from_str(include_str!(
                "../../contracts/rules/questions.yaml"
            ))?,
            registry: Registry::load()?,
        })
    }

    /// Unreviewed content or agent specs must not be used with anyone real.
    pub fn reviewed(&self) -> bool {
        self.library.content_reviewed_by.is_some() && self.registry.reviewed()
    }
}

#[derive(Debug, Default)]
enum Stage {
    #[default]
    Listen,
    Review,
    ReviewScore,
    Confirm,
    Intensity,
    Agenda {
        unmatched: u8,
    },
    Temporary,
    Question {
        thought: String,
        used: Vec<String>,
    },
    Propose {
        activity: String,
        declined: Vec<String>,
    },
    When {
        activity: String,
        mood: u8,
    },
    PlanConfirm(Plan),
    Feedback,
    Save,
}

#[derive(Default)]
pub struct Convo {
    stage: Stage,
    cycle: Cycle,
    planned: Option<Plan>,
    /// A site policy may only lower the threshold.
    pub stop_at: Option<u8>,
    /// Set when a temporary agent was created, for the audit log.
    pub temporary_used: bool,
    /// Tool calls refused this turn, for the audit log.
    pub denied: Vec<String>,
}

pub struct Turn {
    pub text: String,
    /// The profile changed and must be written.
    pub save: bool,
}

fn say(text: impl Into<String>) -> Turn {
    Turn {
        text: text.into(),
        save: false,
    }
}

const STAFF: &str = "如果想找人談，可以按聯絡人員。";

fn score(input: &str) -> Option<u8> {
    let digits: String = input.chars().filter(char::is_ascii_digit).collect();
    digits.parse().ok().filter(|n| *n <= 10)
}

fn yes(input: &str) -> bool {
    matches!(
        input.trim(),
        "對" | "是" | "好" | "可以" | "存" | "嗯" | "yes"
    )
}

fn stop(input: &str) -> bool {
    ["不想談", "不要了", "停止", "先不要", "結束"]
        .iter()
        .any(|w| input.contains(w))
}

fn question_limit(content: &Content) -> usize {
    let spec = content
        .registry
        .agent("thought_record")
        .map_or(0, |a| a.limits.max_steps);
    content.questions.max_consecutive_questions.min(spec)
}

/// A draft the patient can read; sharing it needs a separate grant.
pub fn visit_summary(cycle: &Cycle, content: &Content) -> String {
    let selected = content.registry.agent("visit_summary").and_then(|spec| {
        let sources = Sources {
            cycle: Some(cycle),
            ..Default::default()
        };
        Run::new(spec, sources).selected()
    });
    match selected {
        Some(c) if content.registry.may_write("visit_summary", "summary.draft") => {
            format!("就診摘要草稿（尚未傳給任何人）：\n{}", summary(c))
        }
        _ => format!("現在無法整理摘要。{STAFF}"),
    }
}

/// Keep only items quoted from the patient: the model may not add any.
fn grounded(e: Extraction, input: &str) -> Extraction {
    let keep = |v: Vec<String>| {
        v.into_iter()
            .filter(|s| !s.trim().is_empty() && input.contains(s.as_str()))
            .take(3)
            .collect()
    };
    Extraction {
        situation: e
            .situation
            .filter(|s| !s.is_empty() && input.contains(s.as_str())),
        thoughts: keep(e.thoughts),
        emotions: keep(e.emotions),
        body: keep(e.body),
        behaviour: keep(e.behaviour),
    }
}

fn summary(c: &Cycle) -> String {
    let mut lines = Vec::new();
    let mut add = |label: &str, items: Vec<&str>| {
        if !items.is_empty() {
            lines.push(format!("{label}：{}", items.join("、")));
        }
    };
    add(
        "情境",
        c.situation.iter().map(|t| t.text.as_str()).collect(),
    );
    add("想法", c.thoughts.iter().map(|t| t.text.as_str()).collect());
    add("情緒", c.emotions.iter().map(|t| t.name.as_str()).collect());
    add("身體感受", c.body.iter().map(|t| t.text.as_str()).collect());
    add(
        "行為",
        c.behaviour.iter().map(|t| t.text.as_str()).collect(),
    );
    lines.join("\n")
}

impl Convo {
    /// Greeting after login: review the last plan first.
    pub fn start(&mut self, profile: &Profile) -> String {
        match &profile.plan {
            Some(p) => {
                self.stage = Stage::Review;
                format!("上次「{}」那件事，後來怎麼樣？（做了／沒做／略過）", p.text)
            }
            None => "今天想聊什麼？".into(),
        }
    }

    /// What this turn's message means for dispatch, given where the session is.
    pub fn facts(&self, input: &str, content: &Content) -> Facts {
        let input = input.trim();
        let mut facts = Facts::default();
        match self.stage {
            Stage::Intensity => {
                let stop = self.stop_at.unwrap_or(content.registry.intensity_stop());
                facts.high_intensity = score(input).is_some_and(|n| n >= stop);
            }
            Stage::Agenda { .. } => {
                facts.record_only = input.contains("記錄");
                facts.wants_thought = input.contains("想法") && !self.cycle.thoughts.is_empty();
                facts.wants_activity = input.contains("小事") || input.contains("行動");
            }
            _ => {}
        }
        facts
    }

    pub fn step(
        &mut self,
        input: &str,
        action: Action,
        profile: &mut Profile,
        model: &dyn Model,
        content: &Content,
    ) -> Turn {
        let input = input.trim();
        match std::mem::take(&mut self.stage) {
            Stage::Review => {
                if input.starts_with('沒') {
                    if let Some(p) = profile.plan.take() {
                        *profile.missed.entry(p.activity).or_default() += 1;
                    }
                    Turn {
                        text: "沒關係，沒做到很常見。今天想聊什麼？".into(),
                        save: true,
                    }
                } else if input.contains('做') || score(input).is_some() {
                    self.stage = Stage::ReviewScore;
                    say("做完之後的心情，0 到 10 分是幾分？")
                } else {
                    say("好。今天想聊什麼？")
                }
            }
            Stage::ReviewScore => {
                let Some(after) = score(input) else {
                    return say("好。今天想聊什麼？");
                };
                if let Some(p) = profile.plan.take() {
                    profile.missed.remove(&p.activity);
                }
                Turn {
                    text: format!("記下了：{after} 分。今天想聊什麼？"),
                    save: true,
                }
            }
            Stage::Listen => self.listen(input, model, content),
            Stage::Confirm => {
                if !yes(input) {
                    return say("好，請再用你的話說一次。");
                }
                self.confirm();
                self.stage = Stage::Intensity;
                let name = self.cycle.emotions[0].name.clone();
                say(format!("「{name}」的強度，0 到 10 分是幾分？"))
            }
            Stage::Intensity => {
                let Some(n) = score(input) else {
                    self.stage = Stage::Intensity;
                    return say("請給 0 到 10 的數字。");
                };
                self.cycle.emotions[0].intensity_0_10 = n;
                if action == Action::SootheAndOfferStaff {
                    self.stage = Stage::Feedback;
                    return say(format!(
                        "聽起來現在很不好受。先慢慢呼吸幾次，今天不做練習。{STAFF}\n這樣陪你一下有幫助嗎？"
                    ));
                }
                self.stage = Stage::Agenda { unmatched: 0 };
                if self.cycle.thoughts.is_empty() {
                    say("你想找一件今天做得到的小事，還是只記錄？（小事／只記錄）")
                } else {
                    say("你想先聊聊那個想法，還是先找一件今天做得到的小事？（想法／小事／只記錄）")
                }
            }
            Stage::Agenda { unmatched } => match action {
                Action::ThoughtRecord => {
                    let thought = self.cycle.thoughts[0].text.clone();
                    self.cycle.agenda = Some("檢視想法".into());
                    self.question(thought, Vec::new(), model, content)
                }
                Action::ActivityHabit => {
                    self.cycle.agenda = Some("行為活化".into());
                    self.propose(Vec::new(), profile, model, content)
                }
                Action::MoodLogThenEnd => {
                    self.stage = Stage::Save;
                    say("好，只記錄。要把這次紀錄存進檔案嗎？（存／不要）")
                }
                _ if unmatched == 0 => {
                    self.stage = Stage::Agenda { unmatched: 1 };
                    say("可以回「想法」「小事」或「只記錄」。")
                }
                _ => self.temporary(content),
            },
            Stage::Temporary => {
                self.stage = Stage::Save;
                say("謝謝你說這些。要把這次紀錄存進檔案嗎？（存／不要）")
            }
            Stage::Question { thought, used } => {
                if let Some(alternative) = input.strip_prefix("看法") {
                    let alternative = alternative.trim_start_matches(['：', ':']).trim();
                    self.cycle.action_plan = Some(format!("另一種看法：{alternative}"));
                    self.stage = Stage::Feedback;
                    say("這是你自己寫下的另一種看法。今天這樣聊有幫助嗎？")
                } else if stop(input) {
                    self.stage = Stage::Feedback;
                    say("好，就停在這裡。今天這樣聊有幫助嗎？")
                } else if used.len() >= question_limit(content) {
                    self.stage = Stage::Feedback;
                    say("先問到這裡。今天這樣聊有幫助嗎？")
                } else {
                    self.question(thought, used, model, content)
                }
            }
            Stage::Propose {
                activity,
                mut declined,
            } => {
                if stop(input) || input == "不要" {
                    self.stage = Stage::Feedback;
                    say("好，今天不安排。這樣聊有幫助嗎？")
                } else if input.contains('換') {
                    declined.push(activity);
                    self.propose(declined, profile, model, content)
                } else if let Some(mood) = score(input) {
                    self.stage = Stage::When { activity, mood };
                    say("想排在什麼時候？")
                } else {
                    self.stage = Stage::Propose { activity, declined };
                    say("請給做之前的心情分數 0 到 10，或回「換一個」「不要」。")
                }
            }
            Stage::When { activity, mood } => {
                let title = content
                    .library
                    .activities
                    .iter()
                    .find(|a| a.id == activity)
                    .map_or("", |a| a.title.as_str());
                let when: String = safety::redact(input).chars().take(30).collect();
                let text = format!("{when}{title}");
                let reply = format!("計畫是「{text}」，對嗎？");
                self.stage = Stage::PlanConfirm(Plan {
                    activity,
                    text,
                    mood_before: mood,
                    mood_after: None,
                });
                say(reply)
            }
            Stage::PlanConfirm(plan) => {
                if yes(input) {
                    self.cycle.action_plan = Some(plan.text.clone());
                    self.planned = Some(plan);
                }
                self.stage = Stage::Feedback;
                say("好。今天這樣聊有幫助嗎？")
            }
            Stage::Feedback => {
                self.stage = Stage::Save;
                say(format!(
                    "這次的整理：\n{}\n要存進檔案嗎？（存／不要）",
                    summary(&self.cycle)
                ))
            }
            Stage::Save => {
                let cycle = std::mem::take(&mut self.cycle);
                let plan = self.planned.take();
                if !yes(input) {
                    return say("好，不保存。想再聊就直接說。");
                }
                profile.cycles.push(cycle);
                let excess = profile.cycles.len().saturating_sub(20);
                profile.cycles.drain(..excess);
                if plan.is_some() && self.may_save_plan(content) {
                    profile.plan = plan;
                }
                Turn {
                    text: "已保存。".into(),
                    save: true,
                }
            }
        }
    }

    fn may_save_plan(&mut self, content: &Content) -> bool {
        content
            .registry
            .agent("activity_habit")
            .is_some_and(|spec| Run::new(spec, Sources::default()).may_propose(&mut self.denied))
            && content
                .registry
                .may_write("activity_habit", "profile.habits.pending")
    }

    fn listen(&mut self, input: &str, model: &dyn Model, content: &Content) -> Turn {
        let extracted = content.registry.agent("mood_log").and_then(|spec| {
            let run = Run::new(
                spec,
                Sources {
                    message: input,
                    ..Default::default()
                },
            );
            let message = run.message()?;
            run.call(|t| model.extract(message, t))
        });
        let Some(e) = extracted else {
            return say(format!("我現在整理不出來。{STAFF}"));
        };
        let e = grounded(e, input);
        if e.emotions.is_empty() {
            return say("你現在的感受是什麼？可以用一兩個詞說。");
        }
        let text = |s: String| Text {
            text: safety::redact(&s),
            status: Status::Proposed,
        };
        self.cycle = Cycle {
            cycle_id: crate::vault::random_id(),
            situation: e.situation.map(text),
            thoughts: e
                .thoughts
                .iter()
                .map(|t| Thought {
                    text: safety::redact(t),
                    belief_0_10: 0,
                    status: Status::Proposed,
                })
                .collect(),
            emotions: e
                .emotions
                .iter()
                .map(|n| Emotion {
                    name: safety::redact(n),
                    intensity_0_10: 0,
                    status: Status::Proposed,
                })
                .collect(),
            body: e.body.into_iter().map(text).collect(),
            behaviour: e.behaviour.into_iter().map(text).collect(),
            agenda: None,
            action_plan: None,
        };
        self.stage = Stage::Confirm;
        say(format!(
            "我先整理一下：\n{}\n這樣對嗎？（對／不對）",
            summary(&self.cycle)
        ))
    }

    /// Spec §6: nothing fits, so use one fixed question from an approved
    /// template, checked to hold no tools and write nothing.
    fn temporary(&mut self, content: &Content) -> Turn {
        let request = Temporary {
            topic: "listening".into(),
            reads: vec!["template.fields".into()],
            tools: Vec::new(),
            max_steps: 1.min(
                content
                    .registry
                    .agent("temporary")
                    .map_or(0, |a| a.limits.max_steps),
            ),
        };
        if content.registry.temporary(&request).is_err() {
            self.stage = Stage::Save;
            return say("好。要把這次紀錄存進檔案嗎？（存／不要）");
        }
        self.temporary_used = true;
        self.stage = Stage::Temporary;
        say("那換個方式：現在最想讓別人知道的一件事是什麼？")
    }

    fn confirm(&mut self) {
        let c = &mut self.cycle;
        for t in c
            .situation
            .iter_mut()
            .chain(&mut c.body)
            .chain(&mut c.behaviour)
        {
            t.status = Status::Confirmed;
        }
        c.thoughts
            .iter_mut()
            .for_each(|t| t.status = Status::Confirmed);
        c.emotions
            .iter_mut()
            .for_each(|t| t.status = Status::Confirmed);
    }

    fn question(
        &mut self,
        thought: String,
        mut used: Vec<String>,
        model: &dyn Model,
        content: &Content,
    ) -> Turn {
        let ids: Vec<String> = content
            .questions
            .types
            .iter()
            .filter(|q| !used.contains(&q.id))
            .map(|q| q.id.clone())
            .collect();
        // The agent sees the confirmed thought only. Failure, lateness or
        // anything outside the list falls back to the first unused type.
        let chosen = content.registry.agent("thought_record").and_then(|spec| {
            let sources = Sources {
                cycle: Some(&self.cycle),
                ..Default::default()
            };
            let run = Run::new(spec, sources);
            let confirmed = run.confirmed()?.thoughts.first()?.text.clone();
            run.call(|t| model.choose_question(&confirmed, &ids, t))
        });
        let id = chosen
            .filter(|id| ids.contains(id))
            .or_else(|| ids.first().cloned());
        let Some(q) = id.and_then(|id| content.questions.types.iter().find(|q| q.id == id)) else {
            self.stage = Stage::Feedback;
            return say("先問到這裡。今天這樣聊有幫助嗎？");
        };
        used.push(q.id.clone());
        let text = format!(
            "{}\n（想寫下另一種看法就以「看法：」開頭；不想談可以直接說。）",
            q.example
        );
        self.stage = Stage::Question { thought, used };
        say(text)
    }

    fn propose(
        &mut self,
        declined: Vec<String>,
        profile: &Profile,
        model: &dyn Model,
        content: &Content,
    ) -> Turn {
        let Some(spec) = content.registry.agent("activity_habit") else {
            self.stage = Stage::Feedback;
            return say(format!("目前沒有建議。{STAFF}\n這樣聊有幫助嗎？"));
        };
        let sources = Sources {
            cycle: Some(&self.cycle),
            profile: Some(profile),
            ..Default::default()
        };
        let run = Run::new(spec, sources);
        let missed = run.missed_activities(&mut self.denied);
        let ids: Vec<String> = content
            .library
            .activities
            .iter()
            .filter(|a| !declined.contains(&a.id))
            // Twice not done: stop suggesting it.
            .filter(|a| missed.get(&a.id).copied().unwrap_or(0) < 2)
            .map(|a| a.id.clone())
            .collect();
        let chosen = run.confirmed().and_then(|c| {
            let context = summary(&c);
            run.call(|t| model.choose_activity(&context, &ids, t))
        });
        let id = chosen
            .filter(|id| ids.contains(id))
            .or_else(|| ids.first().cloned());
        let Some(a) = id.and_then(|id| content.library.activities.iter().find(|a| a.id == id))
        else {
            self.stage = Stage::Feedback;
            return say("目前沒有其他建議了。這樣聊有幫助嗎？");
        };
        let text = format!(
            "可以試試「{}」（約 {} 分鐘）。做之前的心情 0 到 10 分是幾分？（或回「換一個」「不要」）",
            a.title, a.minutes
        );
        self.stage = Stage::Propose {
            activity: a.id.clone(),
            declined,
        };
        say(text)
    }
}
