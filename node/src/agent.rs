//! One agent's turn. It gets only the data its spec lists, reaches the profile
//! only through listed tools, and each model call has the spec's deadline and
//! retry count.

use crate::{
    cbt::{Cycle, Profile, Status},
    spec::AgentSpec,
};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

#[derive(Default, Clone, Copy)]
pub struct Sources<'a> {
    pub message: &'a str,
    pub cycle: Option<&'a Cycle>,
    pub profile: Option<&'a Profile>,
}

pub struct Run<'a> {
    spec: &'a AgentSpec,
    sources: Sources<'a>,
}

impl<'a> Run<'a> {
    pub fn new(spec: &'a AgentSpec, sources: Sources<'a>) -> Self {
        Self { spec, sources }
    }

    pub fn message(&self) -> Option<&'a str> {
        self.spec
            .may_read("message.current")
            .then_some(self.sources.message)
    }

    /// Only what the patient has confirmed.
    pub fn confirmed(&self) -> Option<Cycle> {
        let c = self
            .sources
            .cycle
            .filter(|_| self.spec.may_read("cycle.confirmed"))?;
        let mut c = c.clone();
        let ok = |s: &Status| *s == Status::Confirmed;
        c.situation = c.situation.filter(|t| ok(&t.status));
        c.thoughts.retain(|t| ok(&t.status));
        c.emotions.retain(|t| ok(&t.status));
        c.body.retain(|t| ok(&t.status));
        c.behaviour.retain(|t| ok(&t.status));
        Some(c)
    }

    /// The items the patient asked to have summarised.
    pub fn selected(&self) -> Option<&'a Cycle> {
        self.sources
            .cycle
            .filter(|_| self.spec.may_read("patient.selected_items"))
    }

    /// The single check in front of every tool.
    fn tool(&self, name: &str, denied: &mut Vec<String>) -> bool {
        let allowed = self.spec.may_use(name);
        if !allowed {
            denied.push(format!("{} {name}", self.spec.id));
        }
        allowed
    }

    /// `profile_read`: how often each activity was planned and not done.
    pub fn missed_activities(&self, denied: &mut Vec<String>) -> BTreeMap<String, u8> {
        match self.sources.profile {
            Some(p)
                if self.tool("profile_read", denied) && self.spec.may_read("profile.habits") =>
            {
                p.missed.clone()
            }
            _ => BTreeMap::new(),
        }
    }

    /// `profile_propose_update`: whether a habit change may be put forward.
    pub fn may_propose(&self, denied: &mut Vec<String>) -> bool {
        self.tool("profile_propose_update", denied)
    }

    /// `None` once every attempt failed or ran late; the caller then uses the
    /// agent's fixed fallback.
    pub fn call<T>(&self, f: impl Fn(Duration) -> anyhow::Result<T>) -> Option<T> {
        within(
            Duration::from_secs(self.spec.limits.timeout_s),
            self.spec.limits.retries,
            f,
        )
    }
}

/// A late answer is discarded even if the model ignored the deadline.
pub fn within<T>(
    timeout: Duration,
    retries: u8,
    f: impl Fn(Duration) -> anyhow::Result<T>,
) -> Option<T> {
    for _ in 0..=retries {
        let start = Instant::now();
        match f(timeout) {
            Ok(v) if start.elapsed() <= timeout => return Some(v),
            _ => eprintln!("model_call_failed"),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spec::Registry;
    use std::cell::Cell;

    #[test]
    fn late_answers_and_errors_use_up_the_attempts() {
        let calls = Cell::new(0);
        let slow = within(Duration::from_millis(1), 1, |_| {
            calls.set(calls.get() + 1);
            std::thread::sleep(Duration::from_millis(5));
            Ok(1)
        });
        assert_eq!((slow, calls.get()), (None, 2));
        calls.set(0);
        let second = within(Duration::from_secs(1), 1, |_| {
            calls.set(calls.get() + 1);
            anyhow::ensure!(calls.get() == 2, "first fails");
            Ok(7)
        });
        assert_eq!((second, calls.get()), (Some(7), 2));
    }

    #[test]
    fn unlisted_data_and_tools_are_out_of_reach() {
        let r = Registry::load().unwrap();
        let cycle = Cycle::default();
        let mut profile = Profile::default();
        profile.missed.insert("a".into(), 2);
        let sources = Sources {
            message: "hi",
            cycle: Some(&cycle),
            profile: Some(&profile),
        };
        let mut denied = Vec::new();

        let mood = Run::new(r.agent("mood_log").unwrap(), sources);
        assert_eq!(mood.message(), Some("hi"));
        assert!(mood.confirmed().is_none() && mood.selected().is_none());
        assert!(mood.missed_activities(&mut denied).is_empty());
        assert!(!mood.may_propose(&mut denied));
        assert_eq!(
            denied,
            ["mood_log profile_read", "mood_log profile_propose_update"]
        );

        let activity = Run::new(r.agent("activity_habit").unwrap(), sources);
        denied.clear();
        assert_eq!(activity.missed_activities(&mut denied).len(), 1);
        assert!(activity.confirmed().is_some() && activity.may_propose(&mut denied));
        assert!(denied.is_empty());
    }
}
