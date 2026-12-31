//! Gathers the facts a verdict depends on and delegates the verdict itself to
//! the pure rules in the gate module.

use std::sync::Arc;
use std::time::Instant;

use crate::config::Config;
use crate::gate::{self, AppSnapshot, Decision};
use crate::k8s::RolloutReader;
use crate::observability::Metrics;

/// Evaluates the gate for one Application.
pub struct Engine {
    cfg: Config,
    reader: Arc<dyn RolloutReader>,
    metrics: Arc<Metrics>,
}

impl Engine {
    /// Builds an engine.
    #[must_use]
    pub fn new(cfg: Config, reader: Arc<dyn RolloutReader>, metrics: Arc<Metrics>) -> Self {
        Self {
            cfg,
            reader,
            metrics,
        }
    }

    /// The effective configuration.
    #[must_use]
    pub const fn config(&self) -> &Config {
        &self.cfg
    }

    /// Lists this Application's Rollouts, then returns the verdict.
    pub async fn evaluate(&self, app: AppSnapshot) -> Decision {
        let verdict = self.judge(&app).await;
        self.metrics.record_decision(&verdict, self.cfg.mode);
        verdict
    }

    async fn judge(&self, app: &AppSnapshot) -> Decision {
        // An exempt Application never costs a lookup.
        if app.skip_requested {
            return gate::decide(app, &[], &self.cfg);
        }
        if !app.local {
            return gate::decide_by_health(app, &self.cfg);
        }

        let started = Instant::now();
        let lookup = self.reader.list(app).await;
        let result = if lookup.is_ok() { "ok" } else { "error" };
        self.metrics
            .observe_rollout_lookup(result, started.elapsed());

        match lookup {
            Ok(rollouts) => gate::decide(app, &rollouts, &self.cfg),
            Err(err) => {
                tracing::warn!(app = %app.name, cluster = %app.cluster, error = %err, "rollout lookup failed");
                self.metrics.record_lookup_failure("rollouts");
                gate::lookup_failed(app, &err.to_string(), &self.cfg)
            }
        }
    }
}

#[cfg(test)]
pub mod testing {
    //! In-memory doubles shared by the engine and the HTTP handler tests.

    use std::sync::Mutex;

    use async_trait::async_trait;

    use crate::gate::{AppSnapshot, RolloutSnapshot};
    use crate::k8s::{ReadError, RolloutReader};

    /// A [`RolloutReader`] over a fixed set of snapshots, optionally failing.
    /// It records the Application of every call.
    #[derive(Default)]
    pub struct FakeReader {
        pub rollouts: Vec<RolloutSnapshot>,
        pub fail: bool,
        pub calls: Mutex<Vec<String>>,
    }

    impl FakeReader {
        pub fn with(rollouts: Vec<RolloutSnapshot>) -> Self {
            Self {
                rollouts,
                ..Self::default()
            }
        }
    }

    #[async_trait]
    impl RolloutReader for FakeReader {
        async fn list(&self, app: &AppSnapshot) -> Result<Vec<RolloutSnapshot>, ReadError> {
            self.calls.lock().unwrap().push(app.name.clone());
            if self.fail {
                return Err(ReadError::List {
                    namespace: app.dest_namespace.clone(),
                    source: kube::Error::Api(Box::new(kube::core::Status::failure(
                        "forbidden",
                        "Forbidden",
                    ))),
                });
            }
            Ok(self.rollouts.clone())
        }
    }

    pub fn rollout(name: &str, stable: &str, current: &str) -> RolloutSnapshot {
        RolloutSnapshot {
            name: name.to_string(),
            namespace: "payments".to_string(),
            strategy: "canary".to_string(),
            stable_hash: stable.to_string(),
            current_hash: current.to_string(),
            ..RolloutSnapshot::default()
        }
    }

    pub fn app(name: &str) -> AppSnapshot {
        AppSnapshot {
            name: name.to_string(),
            dest_namespace: "payments".to_string(),
            local: true,
            ..AppSnapshot::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::testing::{FakeReader, app, rollout};
    use super::*;
    use crate::gate::Code;

    fn engine(cfg: &str, reader: FakeReader) -> (Engine, Arc<FakeReader>, Arc<Metrics>) {
        let metrics = Arc::new(Metrics::new());
        let cfg = Config::parse(cfg).unwrap();
        let reader = Arc::new(reader);
        (
            Engine::new(
                cfg,
                Arc::clone(&reader) as Arc<dyn RolloutReader>,
                Arc::clone(&metrics),
            ),
            reader,
            metrics,
        )
    }

    #[tokio::test]
    async fn exempt_never_lists_anything() {
        let (eng, reader, metrics) = engine(
            "{}",
            FakeReader {
                fail: true,
                ..FakeReader::default()
            },
        );
        let mut exempt = app("prd-api");
        exempt.skip_requested = true;
        let verdict = eng.evaluate(exempt).await;
        assert_eq!(verdict.code, Code::Exempt);
        assert!(reader.calls.lock().unwrap().is_empty());
        assert!(metrics.encode().unwrap().contains(r#"code="Exempt""#));
        assert_eq!(eng.config().argocd.namespace, "argocd");
    }

    #[tokio::test]
    async fn a_remote_destination_is_judged_by_health_without_a_lookup() {
        let (eng, reader, metrics) = engine("{}", FakeReader::default());
        let mut remote = app("prd-api");
        remote.local = false;
        remote.cluster = "prd".to_string();
        remote.rollouts = vec!["api".to_string()];
        remote.health = "Suspended".to_string();

        let verdict = eng.evaluate(remote).await;
        assert_eq!(verdict.code, Code::CanaryInProgress);
        assert!(!verdict.allowed);
        assert!(reader.calls.lock().unwrap().is_empty());
        assert!(
            metrics
                .encode()
                .unwrap()
                .contains(r#"code="CanaryInProgress""#)
        );
    }

    #[tokio::test]
    async fn mid_canary_denies_and_counts() {
        let (eng, _, metrics) = engine("{}", FakeReader::with(vec![rollout("api", "a", "b")]));
        let verdict = eng.evaluate(app("prd-api")).await;
        assert_eq!(verdict.code, Code::CanaryInProgress);
        assert!(!verdict.allowed);
        let text = metrics.encode().unwrap();
        assert!(
            text.contains(r#"code="CanaryInProgress",allowed="false",mode="enforce""#),
            "{text}"
        );
        assert!(
            text.contains(r#"rollout_lookup_duration_seconds_count{result="ok"} 1"#),
            "{text}"
        );
    }

    #[tokio::test]
    async fn list_failure_is_not_no_rollouts() {
        let (eng, _, metrics) = engine(
            "{}",
            FakeReader {
                fail: true,
                ..FakeReader::default()
            },
        );
        let verdict = eng.evaluate(app("prd-api")).await;
        assert_eq!(verdict.code, Code::LookupFailed);
        assert!(!verdict.allowed);
        let text = metrics.encode().unwrap();
        assert!(
            text.contains(r#"lookup_failures_total{kind="rollouts"} 1"#),
            "{text}"
        );
        assert!(
            text.contains(r#"rollout_lookup_duration_seconds_count{result="error"} 1"#),
            "{text}"
        );
    }
}
