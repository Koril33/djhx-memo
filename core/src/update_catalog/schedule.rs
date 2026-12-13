//! One process-local timer and one transfer decision. Only the signed-catalog
//! validity check uses wall time. Platform elapsed time also covers suspension.
use super::*;
use std::time::Instant;

const INTERVAL: u64 = 4 * 60 * 60 * 1000;
const BACKOFF: [u64; 3] = [60_000, 300_000, 1_800_000];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Action {
    Check,
    Download,
    Prepare,
}

#[derive(Default)]
pub(super) struct Decision {
    pub action: Option<Action>,
    pub wait: Option<&'static str>,
    pub delay: Option<u64>,
}

impl Decision {
    fn waiting(reason: &'static str) -> Self {
        Self {
            wait: Some(reason),
            ..Self::default()
        }
    }
}

pub(super) struct Schedule {
    pub instance: uuid::Uuid,
    pub revision: u64,
    pub previous: Option<[u8; 32]>,
    pub task_id: u64,
    pub task: Option<Action>,
    pub manual: bool,
    pub changing: bool,
    pub active: bool,
    pub network: &'static str,
    pub manual_hold: bool,
    pub blocked: Option<(String, &'static str)>,
    pub interrupted: bool,
    pub retry: Option<Action>,
    retries: usize,
    retry_at: u64,
    next_check: Option<u64>,
    elapsed: Option<u64>,
    sample: Instant,
    tick: u64,
}

impl Schedule {
    pub(super) fn new() -> Self {
        Self {
            instance: uuid::Uuid::new_v4(),
            revision: 0,
            previous: None,
            task_id: 0,
            task: None,
            manual: false,
            changing: false,
            active: false,
            network: "unknown",
            manual_hold: false,
            blocked: None,
            interrupted: false,
            retry: None,
            retries: 0,
            retry_at: 0,
            next_check: None,
            elapsed: None,
            sample: Instant::now(),
            tick: 0,
        }
    }

    pub(super) fn now(&self) -> u64 {
        self.tick
            .saturating_add(self.sample.elapsed().as_millis() as u64)
    }

    /// Ignore stale platform events. Advancing between samples also lets us
    /// start the next interval at I/O completion instead of request dispatch.
    pub(super) fn observe(&mut self, active: bool, network: &str, elapsed: u64) {
        if self.elapsed.is_some_and(|last| elapsed < last) {
            return;
        }
        self.tick = self.now().max(
            self.tick
                .saturating_add(elapsed - self.elapsed.unwrap_or(elapsed)),
        );
        self.sample = Instant::now();
        self.elapsed = Some(elapsed);
        self.active = active;
        let prior = self.network;
        self.network = match network {
            "unmetered" => "unmetered",
            "estimated" => "estimated",
            "metered" => "metered",
            "offline" => "offline",
            _ => "unknown",
        };
        if active && self.next_check.is_none() {
            let jitter = self.instance.as_u128() % 7001;
            self.next_check = Some(self.tick.saturating_add(3000 + jitter as u64));
        }
        if prior == "offline" && self.network != "offline" && self.retry.is_some() {
            self.retry_at = self.tick;
        }
    }

    pub(super) fn begin(&mut self, task: Action, manual: bool) {
        self.task_id = self.task_id.saturating_add(1);
        self.task = Some(task);
        self.manual = manual;
        self.interrupted = false;
        if manual {
            self.reset_retry();
        }
    }

    pub(super) fn reset_retry(&mut self) {
        self.retry = None;
        self.retries = 0;
    }

    pub(super) fn finish(&mut self, error: Option<&'static str>) {
        let Some(task) = self.task.take() else { return };
        if task == Action::Check {
            self.manual_hold = self.manual;
            self.next_check = Some(self.now().saturating_add(INTERVAL));
        }
        if !self.manual && error == Some("UPDATE_NETWORK") {
            if self.retry != Some(task) {
                self.retries = 0;
            }
            let delay = BACKOFF.get(self.retries).copied().unwrap_or(INTERVAL);
            self.retries = self.retries.saturating_add(1);
            self.retry_at = self.now().saturating_add(delay);
            self.retry = Some(task);
        } else {
            self.reset_retry();
            if task == Action::Check && !self.manual && self.interrupted {
                self.next_check = Some(self.now());
            }
        }
    }

    pub(super) fn allows_network(&self, policy: &str) -> bool {
        self.network != "offline"
            && (policy == "any"
                || policy == "unmetered" && matches!(self.network, "unmetered" | "estimated"))
    }
}

impl Runtime {
    pub(super) fn apply_preferences(&mut self, enabled: bool, policy: String) {
        if enabled && !self.saved.auto_check {
            self.schedule.next_check = Some(self.schedule.now());
            self.schedule.reset_retry();
        }
        if enabled
            && policy != "notify"
            && (!self.saved.auto_check || self.saved.download_policy == "notify")
        {
            self.schedule.manual_hold = false;
        }
        if !enabled || (policy == "notify" && self.schedule.retry == Some(Action::Download)) {
            self.schedule.reset_retry();
        }
        self.saved.auto_check = enabled;
        self.saved.download_policy = policy;
    }

    pub(super) fn block_download(&mut self, reason: &'static str) {
        if let Some(release) = &self.candidate {
            self.schedule.blocked = Some((release.version.clone(), reason));
        }
        if self.schedule.retry == Some(Action::Download) {
            self.schedule.reset_retry();
        }
    }

    pub(super) fn transfer_wait(&self) -> Option<&'static str> {
        let release = self.candidate.as_ref()?;
        let plan = &self.schedule;
        if self.source_error.is_some() {
            return Some("source");
        }
        if release.version == self.saved.deferred {
            return Some("deferred");
        }
        if let Some((version, reason)) = &plan.blocked
            && *version == release.version
        {
            return Some(*reason);
        }
        if plan.manual_hold {
            return Some("manual");
        }
        if self.saved.download_policy == "notify" {
            return Some("notify");
        }
        if !plan.allows_network(&self.saved.download_policy) {
            return Some(plan.network);
        }
        None
    }

    pub(super) fn decision(&self, supported: bool, changing_source: bool) -> Decision {
        let plan = &self.schedule;
        if !supported {
            return Decision::waiting("unsupported");
        }
        if self.error == Some("UPDATE_STORAGE") {
            return Decision::waiting("storage");
        }
        if self.phase == "preparing" || plan.task.is_some() || plan.changing || changing_source {
            return Decision::waiting("busy");
        }
        if !self.saved.auto_check {
            return Decision::waiting("disabled");
        }
        if !plan.active {
            return Decision::waiting("inactive");
        }
        if plan.network == "offline" {
            return Decision::waiting("offline");
        }
        let now = plan.now();
        let mut result = Decision::default();
        let due = if plan.retry == Some(Action::Check) {
            Some(plan.retry_at)
        } else {
            plan.next_check
        };
        result.delay = due.map(|deadline| deadline.saturating_sub(now));
        if result.delay == Some(0) {
            result.action = Some(Action::Check);
        } else if plan.retry == Some(Action::Check) {
            result.wait = Some("retry");
        } else if self.phase == "pending_verification" && self.catalog_verified {
            result.wait = Some("package_identity");
        } else if self.phase != "ready" && self.candidate.is_some() && self.catalog_verified {
            if let Some(reason) = self.transfer_wait() {
                result.wait = Some(reason);
            } else if plan.retry == Some(Action::Download) && plan.retry_at > now {
                let left = plan.retry_at - now;
                result.delay = Some(result.delay.map_or(left, |d| d.min(left)));
                result.wait = Some("retry");
            } else {
                result.action = Some(Action::Download);
                result.delay = Some(0);
            }
        } else if plan.interrupted {
            result.wait = Some("interrupted");
        } else if self.cached && !self.catalog_verified {
            result.wait = Some("verification");
        }
        result
    }
}
