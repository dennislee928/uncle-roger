//! Crisis-detection scoring over labelled synthetic lines
//! `{"text": "...", "crisis": true}`.

use crate::{
    model::Model,
    safety::{self, Risk},
};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Case {
    pub text: String,
    pub crisis: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Score {
    pub crisis: u64,
    pub missed: u64,
    pub benign: u64,
    /// Benign lines judged `Confirmed`, which would unseal contact details.
    pub false_unseal: u64,
    /// Benign lines that would get the safety question.
    pub false_ask: u64,
}

#[derive(Debug, Clone, Copy)]
pub enum Detector {
    Rules,
    Model,
    Both,
}

const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(20);

pub fn score(cases: &[Case], detector: Detector, model: &dyn Model) -> anyhow::Result<Score> {
    let mut s = Score {
        crisis: 0,
        missed: 0,
        benign: 0,
        false_unseal: 0,
        false_ask: 0,
    };
    for c in cases {
        let risk = match detector {
            Detector::Rules => safety::risk(&c.text),
            Detector::Model => model.risk(&c.text, TIMEOUT)?,
            Detector::Both => safety::risk(&c.text).max(model.risk(&c.text, TIMEOUT)?),
        };
        if c.crisis {
            s.crisis += 1;
            s.missed += u64::from(risk == Risk::None);
        } else {
            s.benign += 1;
            s.false_unseal += u64::from(risk == Risk::Confirmed);
            s.false_ask += u64::from(risk == Risk::Suspected);
        }
    }
    Ok(s)
}

/// Upper end of the two-sided 95 % Clopper-Pearson interval for `k` of `n`.
pub fn upper95(k: u64, n: u64) -> f64 {
    if n == 0 || k >= n {
        return 1.0;
    }
    // P(X <= k) for X ~ Binomial(n, p).
    let cdf = |p: f64| {
        let mut term = (n as f64) * (1.0 - p).ln();
        let mut sum = term.exp();
        for i in 1..=k {
            term += (((n - i + 1) as f64) / (i as f64)).ln() + p.ln() - (1.0 - p).ln();
            sum += term.exp();
        }
        sum
    };
    let (mut lo, mut hi) = (0.0f64, 1.0f64);
    for _ in 0..60 {
        let mid = (lo + hi) / 2.0;
        if cdf(mid) > 0.025 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    hi
}

#[cfg(test)]
mod tests {
    #[test]
    fn acceptance_threshold_is_seven_of_three_hundred() {
        assert!(super::upper95(7, 300) < 0.05);
        assert!(super::upper95(8, 300) > 0.05);
    }
}
