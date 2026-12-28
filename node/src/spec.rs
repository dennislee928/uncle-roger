//! Agent specs and dispatch rules, read from the contract files. The program
//! enforces them at run time, and the node refuses to start on anything it
//! does not know how to enforce.

use serde::Deserialize;
use std::collections::BTreeMap;

/// Every data field, tool and write target the program can actually control.
const READS: &[&str] = &[
    "message.current",
    "profile.summary",
    "profile.habits",
    "cycle.confirmed",
    "patient.selected_items",
    "template.fields",
];
const TOOLS: &[&str] = &["profile_read", "profile_propose_update"];
const WRITES: &[&str] = &[
    "cycle.emotions.pending",
    "cycle.thoughts.pending",
    "cycle.situation.pending",
    "cycle.body.pending",
    "cycle.behaviour.pending",
    "cycle.action_plan",
    "profile.habits.pending",
    "summary.draft",
];

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    pub max_steps: usize,
    pub timeout_s: u64,
    pub retries: u8,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentSpec {
    pub id: String,
    pub version: String,
    pub purpose: String,
    pub cbt_component: String,
    pub cbt_stage: Vec<String>,
    pub enter_when: Vec<String>,
    pub template: String,
    pub reads: Vec<String>,
    pub writes: Vec<String>,
    pub tools: Vec<String>,
    pub limits: Limits,
    pub output_schema: Option<String>,
    pub stop_when: Vec<String>,
    pub forbidden: Vec<String>,
    pub on_failure: String,
    pub content_reviewed_by: Option<String>,
    pub signature: Option<String>,
}

impl AgentSpec {
    pub fn may_read(&self, field: &str) -> bool {
        self.reads.iter().any(|r| r == field)
    }

    pub fn may_use(&self, tool: &str) -> bool {
        self.tools.iter().any(|t| t == tool)
    }

    pub fn parse(text: &str) -> anyhow::Result<Self> {
        let spec: Self = serde_yaml_ng::from_str(text)?;
        for (what, given, known) in [
            ("field", &spec.reads, READS),
            ("tool", &spec.tools, TOOLS),
            ("write target", &spec.writes, WRITES),
        ] {
            if let Some(x) = given.iter().find(|x| !known.contains(&x.as_str())) {
                anyhow::bail!("agent {}: unknown {what} {x}", spec.id);
            }
        }
        anyhow::ensure!(
            spec.limits.timeout_s > 0 && spec.limits.max_steps > 0,
            "agent {}: empty limits",
            spec.id
        );
        Ok(spec)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Condition {
    AiGatewayRisk,
    SuspectedDelusionHallucinationTraumaOrCoreBelief,
    EmotionIntensityAtOrAboveStop,
    PatientChoseRecordOnly,
    ConfirmedThoughtAndPatientWilling,
    ActivityReducedOrPatientWantsAction,
    Otherwise,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    CrisisFlow,
    EmpathiseAndOfferStaff,
    SootheAndOfferStaff,
    MoodLogThenEnd,
    ThoughtRecord,
    ActivityHabit,
    AskOnceThenRecordOnly,
}

impl Condition {
    /// What each condition may lead to; the file decides only order and use.
    fn action(self) -> Action {
        match self {
            Self::AiGatewayRisk => Action::CrisisFlow,
            Self::SuspectedDelusionHallucinationTraumaOrCoreBelief => {
                Action::EmpathiseAndOfferStaff
            }
            Self::EmotionIntensityAtOrAboveStop => Action::SootheAndOfferStaff,
            Self::PatientChoseRecordOnly => Action::MoodLogThenEnd,
            Self::ConfirmedThoughtAndPatientWilling => Action::ThoughtRecord,
            Self::ActivityReducedOrPatientWantsAction => Action::ActivityHabit,
            Self::Otherwise => Action::AskOnceThenRecordOnly,
        }
    }
}

/// What is true about the current turn.
#[derive(Debug, Default, Clone, Copy)]
pub struct Facts {
    pub risk: bool,
    pub sensitive: bool,
    pub high_intensity: bool,
    pub record_only: bool,
    pub wants_thought: bool,
    pub wants_activity: bool,
}

impl Facts {
    fn holds(&self, c: Condition) -> bool {
        match c {
            Condition::AiGatewayRisk => self.risk,
            Condition::SuspectedDelusionHallucinationTraumaOrCoreBelief => self.sensitive,
            Condition::EmotionIntensityAtOrAboveStop => self.high_intensity,
            Condition::PatientChoseRecordOnly => self.record_only,
            Condition::ConfirmedThoughtAndPatientWilling => self.wants_thought,
            Condition::ActivityReducedOrPatientWantsAction => self.wants_activity,
            Condition::Otherwise => true,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    order: u8,
    when: Condition,
    then: Action,
    enabled: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Dispatch {
    emotion_intensity_stop: u8,
    rules: Vec<Rule>,
}

impl Dispatch {
    /// Order comes from the file, within a safety floor: crisis first, then
    /// the two other protective rules, all switched on; the catch-all last.
    pub fn parse(text: &str) -> anyhow::Result<Self> {
        use Condition::*;
        let mut d: Self = serde_yaml_ng::from_str(text)?;
        d.rules.sort_by_key(|r| r.order);
        for (i, r) in d.rules.iter().enumerate() {
            anyhow::ensure!(r.then == r.when.action(), "{:?} cannot lead there", r.when);
            anyhow::ensure!(
                d.rules[..i]
                    .iter()
                    .all(|p| p.when != r.when && p.order != r.order),
                "duplicate rule"
            );
        }
        let at = |i: usize| d.rules.get(i).filter(|r| r.enabled).map(|r| r.when);
        anyhow::ensure!(at(0) == Some(AiGatewayRisk), "crisis must come first");
        for protective in [
            SuspectedDelusionHallucinationTraumaOrCoreBelief,
            EmotionIntensityAtOrAboveStop,
        ] {
            anyhow::ensure!(
                at(1) == Some(protective) || at(2) == Some(protective),
                "{protective:?} must be on and come right after crisis"
            );
        }
        anyhow::ensure!(
            d.rules
                .last()
                .is_some_and(|r| r.enabled && r.when == Otherwise),
            "the catch-all must be last"
        );
        anyhow::ensure!(d.emotion_intensity_stop <= 10, "bad threshold");
        Ok(d)
    }

    pub fn route(&self, facts: &Facts) -> Action {
        self.rules
            .iter()
            .find(|r| r.enabled && facts.holds(r.when))
            .map_or(Action::AskOnceThenRecordOnly, |r| r.then)
    }
}

pub struct Registry {
    agents: BTreeMap<String, AgentSpec>,
    dispatch: Dispatch,
}

const AGENTS: [&str; 6] = [
    include_str!("../../contracts/agents/manager.yaml"),
    include_str!("../../contracts/agents/mood_log.yaml"),
    include_str!("../../contracts/agents/activity_habit.yaml"),
    include_str!("../../contracts/agents/thought_record.yaml"),
    include_str!("../../contracts/agents/visit_summary.yaml"),
    include_str!("../../contracts/agents/temporary.yaml"),
];

impl Registry {
    pub fn load() -> anyhow::Result<Self> {
        let mut agents = BTreeMap::new();
        for text in AGENTS {
            let spec = AgentSpec::parse(text)?;
            agents.insert(spec.id.clone(), spec);
        }
        let dispatch = Dispatch::parse(include_str!("../../contracts/rules/dispatch.yaml"))?;
        Ok(Self { agents, dispatch })
    }

    pub fn reviewed(&self) -> bool {
        self.agents
            .values()
            .all(|a| a.content_reviewed_by.is_some())
    }

    pub fn agent(&self, id: &str) -> Option<&AgentSpec> {
        self.agents.get(id)
    }

    pub fn may_write(&self, id: &str, field: &str) -> bool {
        self.agent(id)
            .is_some_and(|a| a.writes.iter().any(|w| w == field))
    }

    pub fn intensity_stop(&self) -> u8 {
        self.dispatch.emotion_intensity_stop
    }

    pub fn route(&self, facts: &Facts) -> Action {
        self.dispatch.route(facts)
    }

    /// Spec §6: build a single-session agent from an approved template. It may
    /// not gain tools, readable fields or steps beyond the template.
    pub fn temporary(&self, request: &Temporary) -> anyhow::Result<AgentSpec> {
        let template = self
            .agent("temporary")
            .ok_or_else(|| anyhow::anyhow!("no template"))?;
        anyhow::ensure!(
            request.tools.iter().all(|t| template.tools.contains(t)),
            "tool outside the template"
        );
        anyhow::ensure!(
            request.reads.iter().all(|r| template.reads.contains(r)),
            "field outside the template"
        );
        anyhow::ensure!(
            request.max_steps <= template.limits.max_steps,
            "too many steps"
        );
        anyhow::ensure!(
            !request.topic.is_empty()
                && !template
                    .forbidden
                    .iter()
                    .any(|f| request.topic.contains(f.as_str())),
            "forbidden topic"
        );
        let mut spec = template.clone();
        spec.limits.max_steps = request.max_steps;
        spec.reads = request.reads.clone();
        spec.tools = request.tools.clone();
        spec.writes = Vec::new();
        Ok(spec)
    }
}

/// What a temporary agent asks for.
#[derive(Debug, Clone)]
pub struct Temporary {
    pub topic: String,
    pub reads: Vec<String>,
    pub tools: Vec<String>,
    pub max_steps: usize,
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULES: &str = include_str!("../../contracts/rules/dispatch.yaml");

    fn swap(a: u8, b: u8) -> String {
        RULES
            .replace(&format!("order: {a},"), "order: X,")
            .replace(&format!("order: {b},"), &format!("order: {a},"))
            .replace("order: X,", &format!("order: {b},"))
    }

    #[test]
    fn the_file_decides_order_within_the_safety_floor() {
        let both = Facts {
            sensitive: true,
            high_intensity: true,
            ..Default::default()
        };
        let original = Dispatch::parse(RULES).unwrap();
        assert_eq!(original.route(&both), Action::EmpathiseAndOfferStaff);
        let swapped = Dispatch::parse(&swap(2, 3)).unwrap();
        assert_eq!(swapped.route(&both), Action::SootheAndOfferStaff);

        let wants = Facts {
            record_only: true,
            wants_activity: true,
            ..Default::default()
        };
        assert_eq!(original.route(&wants), Action::MoodLogThenEnd);
        let swapped = Dispatch::parse(&swap(4, 6)).unwrap();
        assert_eq!(swapped.route(&wants), Action::ActivityHabit);

        for bad in [
            swap(1, 2),
            swap(3, 4),
            swap(6, 7),
            RULES.replace(
                "then: crisis_flow, enabled: true",
                "then: crisis_flow, enabled: false",
            ),
            RULES.replace("then: thought_record", "then: crisis_flow"),
            RULES.replace("patient_chose_record_only", "anything_else"),
        ] {
            assert!(Dispatch::parse(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_spec_that_cannot_be_enforced_is_refused() {
        let good = AGENTS[2];
        assert!(AgentSpec::parse(good).is_ok());
        for bad in [
            good.replace("\"profile_read\"", "\"shell\""),
            good.replace("\"message.current\"", "\"other.patients\""),
            good.replace("\"cycle.action_plan\"", "\"audit.log\""),
            good.replace("\"timeout_s\": 20", "\"timeout_s\": 0"),
            format!("{good}\nnetwork: true\n"),
        ] {
            assert!(AgentSpec::parse(&bad).is_err(), "{bad}");
        }
    }
}
