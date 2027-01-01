//! Logs a work loop that stopped making progress.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use tokio_util::sync::CancellationToken;
use tracing::{error, info, warn};

/// Slack on top of the time a loop may idle between two passes.
pub const GRACE: Duration = Duration::from_mins(2);
const CHECK: Duration = Duration::from_secs(15);
const REPEAT: Duration = Duration::from_mins(5);

type IdleLimit = Box<dyn Fn() -> Option<Duration> + Send + Sync>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

struct State {
    next: u64,
    running: BTreeMap<u64, (Instant, Duration)>,
    idle_since: Instant,
    stalled: Option<Stalled>,
}

#[derive(Clone, Copy)]
struct Stalled {
    since: Instant,
    reported: Instant,
}

/// The sign of life of one loop.
#[derive(Clone)]
pub struct Pulse(Arc<Mutex<State>>);

impl Default for Pulse {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(State {
            next: 0,
            running: BTreeMap::new(),
            idle_since: Instant::now(),
            stalled: None,
        })))
    }
}

impl Pulse {
    /// Marks a pass as running until the guard drops. `limit` is how long it may take.
    #[must_use]
    pub fn start(&self, limit: Duration) -> Pass {
        let mut state = lock(&self.0);
        let id = state.next;
        state.next += 1;
        state.running.insert(id, (Instant::now(), limit));
        drop(state);
        Pass {
            pulse: self.clone(),
            id,
        }
    }

    fn check(&self, idle_limit: Option<Duration>, now: Instant) -> Option<Verdict> {
        let mut state = lock(&self.0);
        let overdue = if state.running.is_empty() {
            if idle_limit.is_none() {
                state.idle_since = now;
            }
            idle_limit
                .filter(|limit| now.saturating_duration_since(state.idle_since) > *limit)
                .map(|limit| (Phase::Idle, state.idle_since, limit))
        } else {
            state
                .running
                .values()
                .filter(|(since, limit)| now.saturating_duration_since(*since) > *limit)
                .min_by_key(|(since, _)| *since)
                .map(|(since, limit)| (Phase::Running, *since, *limit))
        };
        match (overdue, state.stalled) {
            (Some((phase, since, limit)), last) => {
                if last.is_some_and(|s| now.saturating_duration_since(s.reported) < REPEAT) {
                    return None;
                }
                state.stalled = Some(Stalled {
                    since: last.map_or(since, |s| s.since),
                    reported: now,
                });
                drop(state);
                Some(Verdict::Stalled {
                    phase,
                    elapsed: now.saturating_duration_since(since),
                    limit,
                })
            }
            (None, Some(stalled)) => {
                state.stalled = None;
                drop(state);
                Some(Verdict::Recovered(
                    now.saturating_duration_since(stalled.since),
                ))
            }
            (None, None) => None,
        }
    }
}

pub struct Pass {
    pulse: Pulse,
    id: u64,
}

impl Drop for Pass {
    fn drop(&mut self) {
        let mut state = lock(&self.pulse.0);
        state.running.remove(&self.id);
        state.idle_since = Instant::now();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Running,
    Idle,
}

#[derive(Debug, PartialEq, Eq)]
enum Verdict {
    Stalled {
        phase: Phase,
        elapsed: Duration,
        limit: Duration,
    },
    Recovered(Duration),
}

impl Verdict {
    fn log(&self, name: &str) {
        match self {
            Self::Stalled {
                phase,
                elapsed,
                limit,
            } => {
                let (elapsed_seconds, limit_seconds) = (elapsed.as_secs(), limit.as_secs());
                match phase {
                    Phase::Running => error!(
                        r#loop = name,
                        phase = "running",
                        elapsed_seconds,
                        limit_seconds,
                        "Loop is stalled, its pass has not finished"
                    ),
                    Phase::Idle => error!(
                        r#loop = name,
                        phase = "idle",
                        elapsed_seconds,
                        limit_seconds,
                        "Loop is stalled, no pass has started"
                    ),
                }
            }
            Self::Recovered(stalled) => info!(
                r#loop = name,
                stalled_seconds = stalled.as_secs(),
                "Loop is running again"
            ),
        }
    }
}

struct Watched {
    name: &'static str,
    pulse: Pulse,
    idle_limit: IdleLimit,
}

#[derive(Clone, Default)]
pub struct Watchdog(Arc<Mutex<Vec<Watched>>>);

impl Watchdog {
    /// `idle_limit` is the longest gap between two passes, or `None` while there is no work.
    pub fn watch(
        &self,
        name: &'static str,
        idle_limit: impl Fn() -> Option<Duration> + Send + Sync + 'static,
    ) -> Pulse {
        let pulse = Pulse::default();
        lock(&self.0).push(Watched {
            name,
            pulse: pulse.clone(),
            idle_limit: Box::new(idle_limit),
        });
        pulse
    }

    fn check(&self, now: Instant) -> Vec<(&'static str, Verdict)> {
        lock(&self.0)
            .iter()
            .filter_map(|w| Some((w.name, w.pulse.check((w.idle_limit)(), now)?)))
            .collect()
    }

    /// Runs on its own thread, so it still reports when every runtime worker is blocked.
    pub fn run(&self, shutdown: CancellationToken) {
        let watchdog = self.clone();
        let spawned = std::thread::Builder::new()
            .name("watchdog".to_string())
            .spawn(move || {
                while !shutdown.is_cancelled() {
                    for (name, verdict) in watchdog.check(Instant::now()) {
                        verdict.log(name);
                    }
                    std::thread::sleep(CHECK);
                }
            });
        if let Err(e) = spawned {
            warn!("Could not start the watchdog, a stalled loop is not logged, {e}");
        }
    }
}

/// Lets a message about a lasting problem through once per period and key.
#[derive(Default)]
pub struct Throttle(Mutex<HashMap<String, Instant>>);

impl Throttle {
    pub fn due(&self, key: &str, period: Duration) -> bool {
        let now = Instant::now();
        let mut seen = lock(&self.0);
        let due = seen
            .get(key)
            .is_none_or(|last| now.saturating_duration_since(*last) >= period);
        if due {
            seen.insert(key.to_string(), now);
        }
        due
    }

    pub fn clear(&self, key: &str) {
        lock(&self.0).remove(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    const LIMIT: Duration = Duration::from_mins(1);

    fn idle(watchdog: &Watchdog, now: Instant) -> Option<Verdict> {
        watchdog.check(now).pop().map(|(_, verdict)| verdict)
    }

    #[test]
    fn a_pass_past_its_limit_is_reported_then_repeated_then_recovers() {
        let watchdog = Watchdog::default();
        let pulse = watchdog.watch("resizer", || None);
        let pass = pulse.start(LIMIT);
        let start = Instant::now();
        assert_eq!(idle(&watchdog, start), None);

        let late = start + LIMIT * 2;
        let Some(Verdict::Stalled { phase, limit, .. }) = idle(&watchdog, late) else {
            panic!("the pass is past its limit");
        };
        assert_eq!((phase, limit), (Phase::Running, LIMIT));
        assert_eq!(idle(&watchdog, late + CHECK), None, "not on every check");
        let repeated = idle(&watchdog, late + REPEAT);
        assert!(matches!(repeated, Some(Verdict::Stalled { .. })));

        drop(pass);
        let recovered = idle(&watchdog, late + REPEAT + CHECK);
        let Some(Verdict::Recovered(stalled)) = recovered else {
            panic!("the pass finished");
        };
        assert!(stalled >= LIMIT * 2, "counted from the start of the pass");
        assert_eq!(idle(&watchdog, late + REPEAT + CHECK * 2), None);
    }

    #[test]
    fn a_loop_is_idle_only_while_it_has_work() {
        let watchdog = Watchdog::default();
        let work = Arc::new(AtomicBool::new(false));
        let has_work = work.clone();
        let pulse = watchdog.watch("agent", move || {
            has_work.load(Ordering::SeqCst).then_some(LIMIT)
        });
        let start = Instant::now();
        assert_eq!(idle(&watchdog, start + LIMIT * 10), None);

        work.store(true, Ordering::SeqCst);
        let now = start + LIMIT * 10;
        assert_eq!(idle(&watchdog, now + LIMIT), None, "counts from the work");
        assert!(matches!(
            idle(&watchdog, now + LIMIT * 2),
            Some(Verdict::Stalled {
                phase: Phase::Idle,
                ..
            })
        ));
        drop(pulse.start(LIMIT));
        assert!(matches!(
            idle(&watchdog, Instant::now()),
            Some(Verdict::Recovered(_))
        ));
    }

    #[test]
    fn one_hanging_pass_is_found_next_to_finished_ones() {
        let pulse = Pulse::default();
        let hanging = pulse.start(LIMIT);
        drop(pulse.start(LIMIT));
        let verdict = pulse.check(Some(LIMIT * 100), Instant::now() + LIMIT * 2);
        assert!(matches!(
            verdict,
            Some(Verdict::Stalled {
                phase: Phase::Running,
                ..
            })
        ));
        drop(hanging);
    }

    #[test]
    fn the_watchdog_thread_reports_and_stops() {
        let watchdog = Watchdog::default();
        let checked = Arc::new(AtomicBool::new(false));
        let seen = checked.clone();
        let _pulse = watchdog.watch("test", move || {
            seen.store(true, Ordering::SeqCst);
            Some(Duration::ZERO)
        });
        let shutdown = CancellationToken::new();
        watchdog.run(shutdown.clone());
        let deadline = Instant::now() + Duration::from_secs(5);
        while !checked.load(Ordering::SeqCst) && Instant::now() < deadline {
            std::thread::yield_now();
        }
        shutdown.cancel();
        assert!(checked.load(Ordering::SeqCst));
        Verdict::Recovered(LIMIT).log("test");
        for phase in [Phase::Running, Phase::Idle] {
            Verdict::Stalled {
                phase,
                elapsed: LIMIT,
                limit: LIMIT,
            }
            .log("test");
        }
    }

    #[test]
    fn a_throttle_lets_one_message_per_period_through() {
        let throttle = Throttle::default();
        assert!(throttle.due("a", LIMIT));
        assert!(!throttle.due("a", LIMIT));
        assert!(throttle.due("b", LIMIT), "keys are independent");
        assert!(throttle.due("a", Duration::ZERO));
        throttle.clear("a");
        assert!(throttle.due("a", LIMIT));
    }
}
