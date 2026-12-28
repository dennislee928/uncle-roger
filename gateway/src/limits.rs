//! Connection limits and the anomaly rule: too many violations from one address
//! blocks it for a while. This looks only at connection behaviour.

use std::{
    collections::HashMap,
    net::IpAddr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

#[derive(Debug, Clone)]
pub struct Limits {
    pub connect_burst: f64,
    pub connects_per_sec: f64,
    pub max_concurrent_per_ip: usize,
    pub frame_burst: f64,
    pub frames_per_sec: f64,
    pub idle_timeout: Duration,
    pub violations_before_block: u32,
    pub block_for: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            connect_burst: 30.0,
            connects_per_sec: 1.0,
            max_concurrent_per_ip: 64,
            frame_burst: 40.0,
            frames_per_sec: 5.0,
            idle_timeout: Duration::from_secs(900),
            violations_before_block: 10,
            block_for: Duration::from_secs(60),
        }
    }
}

/// Counters only; nothing that identifies a client.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stats {
    pub refused: u64,
    pub violations: u64,
    pub blocks: u64,
}

pub(crate) struct Bucket {
    tokens: f64,
    burst: f64,
    rate: f64,
    at: Instant,
}

impl Bucket {
    pub(crate) fn new(burst: f64, rate: f64) -> Self {
        Self {
            tokens: burst,
            burst,
            rate,
            at: Instant::now(),
        }
    }

    pub(crate) fn take(&mut self) -> bool {
        let now = Instant::now();
        self.tokens =
            (self.tokens + now.duration_since(self.at).as_secs_f64() * self.rate).min(self.burst);
        self.at = now;
        if self.tokens < 1.0 {
            return false;
        }
        self.tokens -= 1.0;
        true
    }
}

struct Peer {
    connects: Bucket,
    open: usize,
    violations: u32,
    blocked_until: Option<Instant>,
}

#[derive(Default)]
struct State {
    peers: HashMap<IpAddr, Peer>,
    stats: Stats,
}

#[derive(Default)]
pub(crate) struct Guard {
    limits: Limits,
    state: Mutex<State>,
}

pub(crate) struct Permit {
    guard: Arc<Guard>,
    ip: IpAddr,
}

impl Drop for Permit {
    fn drop(&mut self) {
        if let Some(p) = self
            .guard
            .state
            .lock()
            .expect("lock")
            .peers
            .get_mut(&self.ip)
        {
            p.open = p.open.saturating_sub(1);
        }
    }
}

impl Guard {
    pub(crate) fn new(limits: Limits) -> Self {
        Self {
            limits,
            state: Mutex::default(),
        }
    }

    pub(crate) fn limits(&self) -> &Limits {
        &self.limits
    }

    pub(crate) fn stats(&self) -> Stats {
        self.state.lock().expect("lock").stats
    }

    fn peer<'a>(&self, state: &'a mut State, ip: IpAddr) -> &'a mut Peer {
        state.peers.entry(ip).or_insert_with(|| Peer {
            connects: Bucket::new(self.limits.connect_burst, self.limits.connects_per_sec),
            open: 0,
            violations: 0,
            blocked_until: None,
        })
    }

    pub(crate) fn admit(self: &Arc<Self>, ip: IpAddr) -> Option<Permit> {
        let mut state = self.state.lock().expect("lock");
        let max = self.limits.max_concurrent_per_ip;
        let p = self.peer(&mut state, ip);
        let blocked = p.blocked_until.is_some_and(|t| Instant::now() < t);
        if blocked || p.open >= max || !p.connects.take() {
            state.stats.refused += 1;
            return None;
        }
        p.open += 1;
        Some(Permit {
            guard: self.clone(),
            ip,
        })
    }

    pub(crate) fn violation(&self, ip: IpAddr) {
        let mut state = self.state.lock().expect("lock");
        state.stats.violations += 1;
        let (limit, block_for) = (self.limits.violations_before_block, self.limits.block_for);
        let p = self.peer(&mut state, ip);
        p.violations += 1;
        if p.violations >= limit {
            p.violations = 0;
            p.blocked_until = Some(Instant::now() + block_for);
            state.stats.blocks += 1;
            eprintln!("address_blocked");
        }
    }
}
