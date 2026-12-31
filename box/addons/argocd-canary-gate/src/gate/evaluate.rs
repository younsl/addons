//! The pure rules. Facts in, verdict out, no I/O.
//!
//! Every message is written for the person who sees it in the Argo CD error
//! toast or in `kubectl describe application`, so it names the Rollout, where
//! the update stands, and what to do about it.

use crate::config::{Config, Mode, OnError};
use crate::gate::types::{AppSnapshot, Code, Decision, RolloutSnapshot, RolloutState};

/// The verdict when the state of the Rollouts could not be read.
///
/// Reporting a failed read as "no Rollouts" would silently open the gate, so
/// the failure stays visible and the `onError` policy decides.
#[must_use]
pub fn lookup_failed(app: &AppSnapshot, error: &str, cfg: &Config) -> Decision {
    let allowed = cfg.on_error == OnError::Allow;
    let outcome = if allowed {
        "allowed because onError is set to allow"
    } else {
        "blocked because onError is set to deny"
    };
    let message = format!(
        "Sync of {} is {outcome}. The gate could not read the state of the \
         Argo Rollouts this Application manages, so it cannot tell whether a \
         canary is in progress: {error}",
        app.name
    );
    let warnings = if allowed {
        vec![message.clone()]
    } else {
        Vec::new()
    };
    Decision {
        app: app.name.clone(),
        namespace: app.dest_namespace.clone(),
        cluster: app.cluster.clone(),
        health: None,
        allowed,
        code: Code::LookupFailed,
        message,
        warnings,
        rollouts: Vec::new(),
    }
}

/// The verdict for an Application on another cluster, whose Rollouts the gate
/// cannot read.
///
/// Argo CD folds Rollout health into the Application: a paused update reads
/// `Suspended` and a running one `Progressing`. Health does not name a
/// strategy, so `rollouts.strategies` does not apply. `Degraded` passes,
/// because an aborted update looks the same as an outage and the sync may be
/// the fix.
#[must_use]
pub fn decide_by_health(app: &AppSnapshot, cfg: &Config) -> Decision {
    if app.rollouts.is_empty() {
        return decide(app, &[], cfg);
    }
    let mut verdict = match app.health.as_str() {
        "Suspended" | "Progressing" => {
            let detail = format!(
                "Argo CD reports the Application as {} and it manages Rollout {} on \
                 cluster {}, so an update counts as in progress.",
                app.health,
                app.rollouts.join(", "),
                app.cluster
            );
            in_progress(app, &detail, cfg)
        }
        "" | "Unknown" => {
            let error = format!(
                "Argo CD does not know the health of the Application on cluster {}",
                app.cluster
            );
            lookup_failed(app, &error, cfg)
        }
        health => Decision {
            message: format!(
                "Sync of {} is allowed. Argo CD reports the Application as {health} on \
                 cluster {}, so no update counts as in progress.",
                app.name, app.cluster
            ),
            ..passed(app)
        },
    };
    verdict.health = Some(app.health.clone());
    verdict
}

fn passed(app: &AppSnapshot) -> Decision {
    Decision {
        app: app.name.clone(),
        namespace: app.dest_namespace.clone(),
        cluster: app.cluster.clone(),
        health: None,
        allowed: true,
        code: Code::Passed,
        message: String::new(),
        warnings: Vec::new(),
        rollouts: Vec::new(),
    }
}

/// The verdict while an update is in flight, denied or warned by `mode`.
fn in_progress(app: &AppSnapshot, detail: &str, cfg: &Config) -> Decision {
    let advice = format!(
        "Wait for the rollout to finish, promote it, or abort it, then sync. \
         To bypass this gate once, annotate the Application with {}=true.",
        cfg.exempt.annotation
    );
    let mut verdict = passed(app);
    verdict.code = Code::CanaryInProgress;
    if cfg.mode == Mode::Enforce {
        verdict.allowed = false;
        verdict.message = format!(
            "Sync of {} is blocked. {detail} Syncing now would hand the Rollout \
             new desired state mid-update and restart the progression. {advice}",
            app.name
        );
    } else {
        verdict.message = format!(
            "Sync of {} proceeded while an update was in progress because mode \
             is set to warn. {detail} {advice}",
            app.name
        );
        verdict.warnings.push(verdict.message.clone());
    }
    verdict
}

/// The verdict for one Application given the Rollouts it manages.
#[must_use]
pub fn decide(app: &AppSnapshot, rollouts: &[RolloutSnapshot], cfg: &Config) -> Decision {
    let mut verdict = passed(app);

    if app.skip_requested {
        verdict.code = Code::Exempt;
        verdict.message = format!(
            "Sync of {} is allowed. The Application carries the {} annotation, \
             so no Rollout state was checked.",
            app.name, cfg.exempt.annotation
        );
        return verdict;
    }

    let mut states: Vec<RolloutState> = rollouts
        .iter()
        .map(|r| RolloutState::of(r, cfg.watches_strategy(&r.strategy)))
        .collect();
    // Watched and in-progress ones first, so the log line and the message lead
    // with what blocked the sync.
    states.sort_by_key(|s| (!s.watched, !s.in_progress, s.name.clone()));
    let watched = states.iter().filter(|s| s.watched).count();

    if watched == 0 {
        verdict.code = Code::NoRollouts;
        verdict.message = format!(
            "Sync of {} is allowed. No Rollout using a watched strategy \
             ({}) belongs to it{}.{}",
            app.name,
            cfg.rollouts.strategies.join(", "),
            where_clause(app),
            ignored_clause(&states)
        );
        verdict.rollouts = states;
        return verdict;
    }

    let active: Vec<&RolloutState> = states
        .iter()
        .filter(|s| s.watched && s.in_progress)
        .collect();

    if active.is_empty() {
        verdict.message = format!(
            "Sync of {} is allowed. {} Rollout{} checked, none has an update in progress.",
            app.name,
            watched,
            plural(watched)
        );
        verdict.rollouts = states;
        return verdict;
    }

    let detail = active
        .iter()
        .map(|s| describe(s))
        .collect::<Vec<_>>()
        .join(" ");
    Decision {
        rollouts: states,
        ..in_progress(app, &detail, cfg)
    }
}

/// One in-flight Rollout as a sentence.
fn describe(state: &RolloutState) -> String {
    let step = if state.step.is_empty() {
        String::new()
    } else {
        format!(" at {}", state.step)
    };
    let condition = if state.aborted {
        ", aborting back to stable"
    } else if state.paused {
        ", paused"
    } else {
        ""
    };
    format!(
        "Rollout {} in namespace {} has a {} update in progress{step}{condition}.",
        state.name, state.namespace, state.strategy
    )
}

fn where_clause(app: &AppSnapshot) -> String {
    let namespace = if app.dest_namespace.is_empty() {
        " in any namespace".to_string()
    } else {
        format!(" in namespace {}", app.dest_namespace)
    };
    if app.local {
        namespace
    } else {
        format!("{namespace} on cluster {}", app.cluster)
    }
}

/// Names the strategies of the Rollouts the gate found but does not judge.
fn ignored_clause(states: &[RolloutState]) -> String {
    let mut strategies: Vec<&str> = states
        .iter()
        .filter(|s| !s.watched)
        .map(|s| match s.strategy.as_str() {
            "" => "unknown",
            strategy => strategy,
        })
        .collect();
    let count = strategies.len();
    if count == 0 {
        return String::new();
    }
    strategies.sort_unstable();
    strategies.dedup();
    format!(
        " {count} Rollout{} using another strategy ({}) ignored.",
        plural(count),
        strategies.join(", ")
    )
}

const fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str) -> AppSnapshot {
        AppSnapshot {
            name: name.to_string(),
            dest_namespace: "payments".to_string(),
            local: true,
            ..AppSnapshot::default()
        }
    }

    fn rollout(name: &str, strategy: &str, stable: &str, current: &str) -> RolloutSnapshot {
        RolloutSnapshot {
            name: name.to_string(),
            namespace: "payments".to_string(),
            strategy: strategy.to_string(),
            stable_hash: stable.to_string(),
            current_hash: current.to_string(),
            ..RolloutSnapshot::default()
        }
    }

    #[test]
    fn skip_annotation_short_circuits() {
        let cfg = Config::default();
        let mut app = app("prd-api");
        app.skip_requested = true;
        let verdict = decide(&app, &[rollout("api", "canary", "a", "b")], &cfg);
        assert_eq!(verdict.code, Code::Exempt);
        assert!(verdict.allowed);
        assert!(
            verdict
                .message
                .contains("canary-gate.younsl.github.io/skip")
        );
        assert!(verdict.rollouts.is_empty(), "{:?}", verdict.rollouts);
    }

    #[test]
    fn no_watched_rollouts_is_allowed() {
        let cfg = Config::default();
        let verdict = decide(&app("prd-api"), &[], &cfg);
        assert_eq!(verdict.code, Code::NoRollouts);
        assert!(verdict.allowed);
        assert!(verdict.message.contains("in namespace payments"));

        // A blueGreen Rollout is invisible under the default strategy list.
        let verdict = decide(
            &app("prd-api"),
            &[rollout("api", "blueGreen", "a", "b")],
            &cfg,
        );
        assert_eq!(verdict.code, Code::NoRollouts);
        assert!(verdict.allowed);
        assert!(
            verdict
                .message
                .contains("1 Rollout using another strategy (blueGreen) ignored."),
            "{}",
            verdict.message
        );
        assert_eq!(verdict.rollouts.len(), 1);
        assert_eq!(verdict.rollouts[0].strategy, "blueGreen");
        assert!(!verdict.rollouts[0].watched);

        let verdict = decide(&app("prd-api"), &[rollout("api", "", "a", "a")], &cfg);
        assert!(verdict.message.contains("(unknown) ignored"));

        let mut cluster_wide = app("prd-api");
        cluster_wide.dest_namespace = String::new();
        let verdict = decide(&cluster_wide, &[], &cfg);
        assert!(verdict.message.contains("in any namespace."));

        let mut remote = app("prd-api");
        remote.local = false;
        remote.cluster = "prd".to_string();
        let verdict = decide(&remote, &[], &cfg);
        assert!(
            verdict
                .message
                .contains("in namespace payments on cluster prd."),
            "{}",
            verdict.message
        );
        assert_eq!(verdict.cluster, "prd");
    }

    #[test]
    fn a_remote_application_is_judged_by_health() {
        let deny = Config::default();
        let judge = |health: &str, cfg: &Config| {
            let remote = AppSnapshot {
                local: false,
                cluster: "prd".to_string(),
                rollouts: vec!["api".to_string()],
                health: health.to_string(),
                ..app("prd-api")
            };
            decide_by_health(&remote, cfg)
        };

        for health in ["Suspended", "Progressing"] {
            let verdict = judge(health, &deny);
            assert_eq!(verdict.code, Code::CanaryInProgress);
            assert!(!verdict.allowed);
            assert_eq!(verdict.health.as_deref(), Some(health));
            assert!(
                verdict.message.contains(&format!(
                    "as {health} and it manages Rollout api on cluster prd"
                )),
                "{}",
                verdict.message
            );
        }
        for health in ["Healthy", "Degraded", "Missing"] {
            let verdict = judge(health, &deny);
            assert_eq!(verdict.code, Code::Passed, "{health}");
            assert!(verdict.allowed);
            assert!(verdict.message.contains(health), "{}", verdict.message);
        }
        for health in ["", "Unknown"] {
            let verdict = judge(health, &deny);
            assert_eq!(verdict.code, Code::LookupFailed, "{health:?}");
            assert!(!verdict.allowed);
        }

        let warn = Config::parse("mode: warn\nonError: allow\n").unwrap();
        let verdict = judge("Suspended", &warn);
        assert!(verdict.allowed);
        assert_eq!(verdict.warnings.len(), 1);
        assert!(judge("Unknown", &warn).allowed);
    }

    #[test]
    fn a_remote_application_without_rollouts_syncs_mid_update() {
        let remote = AppSnapshot {
            local: false,
            cluster: "prd".to_string(),
            health: "Progressing".to_string(),
            ..app("prd-api")
        };
        let verdict = decide_by_health(&remote, &Config::default());
        assert_eq!(verdict.code, Code::NoRollouts);
        assert!(verdict.allowed);
        assert_eq!(verdict.health, None);
    }

    #[test]
    fn settled_rollouts_pass() {
        let cfg = Config::default();
        let verdict = decide(
            &app("prd-api"),
            &[
                rollout("api", "canary", "aaa", "aaa"),
                rollout("worker", "canary", "bbb", "bbb"),
            ],
            &cfg,
        );
        assert_eq!(verdict.code, Code::Passed);
        assert!(verdict.allowed);
        assert!(verdict.message.contains("2 Rollouts checked"));
        assert_eq!(verdict.rollouts.len(), 2);
        assert!(verdict.warnings.is_empty(), "{:?}", verdict.warnings);
    }

    #[test]
    fn one_rollout_prints_singular() {
        let cfg = Config::default();
        let verdict = decide(&app("prd-api"), &[rollout("api", "canary", "a", "a")], &cfg);
        assert!(
            verdict.message.contains("1 Rollout checked"),
            "{}",
            verdict.message
        );
    }

    #[test]
    fn in_progress_canary_denies_in_enforce_mode() {
        let cfg = Config::default();
        let mut mid = rollout("api", "canary", "aaa", "bbb");
        mid.current_step = Some(3);
        mid.total_steps = 8;
        mid.paused = true;
        let verdict = decide(
            &app("prd-api"),
            &[rollout("worker", "canary", "ccc", "ccc"), mid],
            &cfg,
        );
        assert_eq!(verdict.code, Code::CanaryInProgress);
        assert!(!verdict.allowed);
        assert!(
            verdict
                .message
                .contains("Rollout api in namespace payments")
        );
        assert!(verdict.message.contains("step 3/8, paused"));
        assert!(verdict.message.contains("annotate the Application"));
        assert_eq!(verdict.rollouts[0].name, "api", "in-progress sorts first");
        assert!(verdict.warnings.is_empty(), "{:?}", verdict.warnings);
    }

    #[test]
    fn warn_mode_allows_with_a_warning() {
        let cfg = Config::parse("mode: warn\n").unwrap();
        let verdict = decide(&app("prd-api"), &[rollout("api", "canary", "a", "b")], &cfg);
        assert_eq!(verdict.code, Code::CanaryInProgress);
        assert!(verdict.allowed);
        assert_eq!(verdict.warnings.len(), 1);
        assert!(verdict.warnings[0].contains("mode is set to warn"));
    }

    #[test]
    fn abort_is_described_as_aborting() {
        let cfg = Config::default();
        let mut aborting = rollout("api", "canary", "aaa", "bbb");
        aborting.aborted = true;
        let verdict = decide(&app("prd-api"), &[aborting], &cfg);
        assert!(!verdict.allowed);
        assert!(
            verdict
                .message
                .contains("update in progress, aborting back to stable."),
            "{}",
            verdict.message
        );
        assert!(!verdict.message.contains("at step"));
    }

    #[test]
    fn a_pause_without_steps_reads_as_a_sentence() {
        let cfg = Config::parse("rollouts:\n  strategies: [blueGreen]\n").unwrap();
        let mut paused = rollout("api", "blueGreen", "a", "b");
        paused.paused = true;
        let verdict = decide(&app("prd-api"), &[paused], &cfg);
        assert!(
            verdict
                .message
                .contains("blueGreen update in progress, paused."),
            "{}",
            verdict.message
        );
    }

    #[test]
    fn hash_disagreement_alone_reads_without_a_condition() {
        let cfg = Config::default();
        let verdict = decide(&app("prd-api"), &[rollout("api", "canary", "a", "b")], &cfg);
        assert!(
            verdict.message.contains("update in progress."),
            "{}",
            verdict.message
        );
    }

    #[test]
    fn blue_green_is_gated_when_configured() {
        let cfg = Config::parse("rollouts:\n  strategies: [blueGreen]\n").unwrap();
        let verdict = decide(
            &app("prd-api"),
            &[
                rollout("api", "blueGreen", "a", "b"),
                rollout("legacy", "canary", "c", "d"),
            ],
            &cfg,
        );
        assert!(!verdict.allowed);
        assert!(verdict.message.contains("blueGreen update"));
        assert!(!verdict.message.contains("legacy"), "{}", verdict.message);
        assert_eq!(verdict.rollouts.len(), 2);
        assert_eq!(verdict.rollouts[0].name, "api", "watched sorts first");
        assert!(verdict.rollouts[0].watched);
        assert!(!verdict.rollouts[1].watched);
    }

    #[test]
    fn an_unwatched_update_never_blocks() {
        let cfg = Config::default();
        let verdict = decide(
            &app("prd-api"),
            &[
                rollout("preview", "blueGreen", "a", "b"),
                rollout("worker", "canary", "c", "c"),
            ],
            &cfg,
        );
        assert_eq!(verdict.code, Code::Passed);
        assert!(verdict.allowed);
        assert!(
            verdict.message.contains("1 Rollout checked"),
            "{}",
            verdict.message
        );
        assert_eq!(verdict.rollouts[0].name, "worker", "watched sorts first");
    }

    #[test]
    fn lookup_failure_follows_on_error() {
        let deny = Config::default();
        let verdict = lookup_failed(&app("prd-api"), "boom", &deny);
        assert_eq!(verdict.code, Code::LookupFailed);
        assert!(!verdict.allowed);
        assert!(verdict.message.contains("boom"));
        assert!(verdict.warnings.is_empty(), "{:?}", verdict.warnings);

        let allow = Config::parse("onError: allow\n").unwrap();
        let verdict = lookup_failed(&app("prd-api"), "boom", &allow);
        assert!(verdict.allowed);
        assert_eq!(verdict.warnings.len(), 1);
        assert!(verdict.warnings[0].contains("onError is set to allow"));
    }
}
