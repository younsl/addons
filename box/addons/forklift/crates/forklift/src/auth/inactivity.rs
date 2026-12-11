//! Global inactivity lock. An account nobody has used for the configured
//! window is locked until an administrator unlocks it.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use tokio_util::sync::CancellationToken;

use crate::meta;

use super::{Result, Service};

/// The latest sign that somebody used the account. Token use counts, so an
/// account that only ever authenticates with a token stays open.
fn last_active(u: &meta::User, token_use: Option<DateTime<Utc>>) -> DateTime<Utc> {
    [u.last_login_at, u.unlocked_at, token_use]
        .into_iter()
        .flatten()
        .fold(u.created_at, DateTime::max)
}

/// How long an account has gone unused under the inactivity policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Idle {
    pub last_active: DateTime<Utc>,
    /// When the account expires if it stays unused. `None` once it is locked.
    pub expires_at: Option<DateTime<Utc>>,
}

impl Service {
    /// The policy window in whole days. Zero when the policy is off.
    pub fn inactivity_lock_days(&self) -> i64 {
        self.inactivity_lock.map_or(0, |window| window.num_days())
    }

    /// Every account the policy covers with its idle state. Robots, disabled
    /// accounts and the bootstrap admin are left out. Empty when the policy
    /// is off.
    async fn inactivity_candidates(&self) -> Result<Vec<(meta::User, Idle)>> {
        let Some(window) = self.inactivity_lock else {
            return Ok(Vec::new());
        };
        let mut token_use: HashMap<i64, DateTime<Utc>> = HashMap::new();
        for t in self.store.list_all_tokens().await? {
            if let Some(at) = t.last_used_at {
                token_use
                    .entry(t.user_id)
                    .and_modify(|seen| *seen = (*seen).max(at))
                    .or_insert(at);
            }
        }
        Ok(self
            .store
            .list_users()
            .await?
            .into_iter()
            .filter(|u| !u.disabled && !u.robot && !self.is_protected_admin(&u.username))
            .map(|u| {
                let last_active = last_active(&u, token_use.get(&u.id).copied());
                let expires_at = (!u.locked()).then_some(last_active + window);
                (
                    u,
                    Idle {
                        last_active,
                        expires_at,
                    },
                )
            })
            .collect())
    }

    /// The idle state of each account the policy covers, by user id.
    pub async fn inactivity_overview(&self) -> Result<HashMap<i64, Idle>> {
        Ok(self
            .inactivity_candidates()
            .await?
            .into_iter()
            .map(|(u, idle)| (u.id, idle))
            .collect())
    }

    /// Locks every account past its expiry and returns their usernames. A
    /// no-op when the policy is off.
    pub async fn lock_inactive_accounts(&self, now: DateTime<Utc>) -> Result<Vec<String>> {
        let mut locked = Vec::new();
        for (u, idle) in self.inactivity_candidates().await? {
            let Some(expires) = idle.expires_at.filter(|at| *at <= now) else {
                continue;
            };
            if self.store.lock_inactive_user(u.id).await? {
                tracing::info!(
                    user = %u.username,
                    expired_at = %expires,
                    "account locked for inactivity"
                );
                locked.push(u.username);
            }
        }
        Ok(locked)
    }

    /// Applies the inactivity policy now and then every `interval`, until
    /// `cancel` fires. Returns at once when the policy is off.
    pub async fn run_inactivity_lock(
        self: Arc<Self>,
        cancel: CancellationToken,
        interval: Duration,
    ) {
        if self.inactivity_lock.is_none() {
            return;
        }
        let mut ticker = tokio::time::interval(interval);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        ticker.tick().await;
        loop {
            if let Err(e) = self.lock_inactive_accounts(Utc::now()).await {
                tracing::warn!(err = %e, "inactivity lock sweep failed");
            }
            tokio::select! {
                () = cancel.cancelled() => return,
                _ = ticker.tick() => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::TimeDelta;

    use super::*;
    use crate::auth::{Error, Options};
    use crate::meta::{Token, User};

    const WINDOW: Duration = Duration::from_hours(90 * 24);

    async fn service(window: Duration) -> (Arc<Service>, Arc<meta::Store>, tempfile::TempDir) {
        let (store, dir) = meta::test_store().await;
        let store = Arc::new(store);
        let svc = Service::new(
            Arc::clone(&store),
            Options {
                session_secret: b"0123456789abcdef0123456789abcdef".to_vec(),
                bootstrap_admin_user: "admin".into(),
                inactivity_lock: window,
                ..Default::default()
            },
        );
        (svc, store, dir)
    }

    async fn user(store: &meta::Store, name: &str, robot: bool) -> User {
        store
            .create_user(User {
                username: name.into(),
                robot,
                ..Default::default()
            })
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn locks_only_idle_human_accounts() {
        let (svc, store, _dir) = service(WINDOW).await;
        let fresh = user(&store, "fresh", false).await;
        let off = user(&store, "off", false).await;
        user(&store, "admin", false).await;
        user(&store, "robot", true).await;
        let by_token = user(&store, "by-token", false).await;
        let idle = user(&store, "idle", false).await;
        store.set_user_disabled(off.id, true).await.unwrap();

        assert!(
            svc.lock_inactive_accounts(Utc::now() + TimeDelta::days(89))
                .await
                .unwrap()
                .is_empty(),
            "nobody is idle inside the window"
        );

        store.touch_last_login(fresh.id).await.unwrap();
        let t = store
            .create_token(Token {
                user_id: by_token.id,
                name: "ci".into(),
                hash: "h".into(),
                scopes_json: "[]".into(),
                ..Default::default()
            })
            .await
            .unwrap();
        store.touch_token(t.id).await.unwrap();

        let locked = svc
            .lock_inactive_accounts(idle.created_at + TimeDelta::days(90))
            .await
            .unwrap();
        assert_eq!(locked, vec!["idle".to_string()]);

        let idle = store.get_user(idle.id).await.unwrap();
        assert!(idle.inactivity_locked());
        assert!(!store.get_user(off.id).await.unwrap().locked());
        assert!(!store.get_user(by_token.id).await.unwrap().locked());
    }

    #[tokio::test]
    async fn unlock_restarts_the_idle_clock() {
        let (svc, store, _dir) = service(WINDOW).await;
        let u = user(&store, "idle", false).await;
        let later = Utc::now() + TimeDelta::days(91);
        assert_eq!(svc.lock_inactive_accounts(later).await.unwrap().len(), 1);
        assert!(
            svc.lock_inactive_accounts(later).await.unwrap().is_empty(),
            "an already locked account is not reported again"
        );

        store.unlock_user(u.id).await.unwrap();
        let u = store.get_user(u.id).await.unwrap();
        assert!(!u.locked() && u.lock_reason.is_empty());
        let unlocked_at = u.unlocked_at.unwrap();
        assert_eq!(
            svc.lock_inactive_accounts(unlocked_at + TimeDelta::days(89))
                .await
                .unwrap()
                .len(),
            0
        );
        assert_eq!(
            svc.lock_inactive_accounts(unlocked_at + TimeDelta::days(91))
                .await
                .unwrap()
                .len(),
            1
        );
    }

    #[tokio::test]
    async fn deadlines_cover_only_lockable_accounts() {
        let (svc, store, _dir) = service(WINDOW).await;
        let open = user(&store, "open", false).await;
        let gone = user(&store, "gone", false).await;
        let robot = user(&store, "robot", true).await;
        let admin = user(&store, "admin", false).await;
        store.lock_inactive_user(gone.id).await.unwrap();

        assert_eq!(svc.inactivity_lock_days(), 90);
        let overview = svc.inactivity_overview().await.unwrap();
        assert_eq!(
            overview[&open.id],
            Idle {
                last_active: open.created_at,
                expires_at: Some(open.created_at + TimeDelta::days(90)),
            }
        );
        assert_eq!(overview[&gone.id].expires_at, None);
        for id in [robot.id, admin.id] {
            assert!(!overview.contains_key(&id));
        }
    }

    #[tokio::test]
    async fn disabled_policy_locks_nobody() {
        let (svc, store, _dir) = service(Duration::ZERO).await;
        user(&store, "idle", false).await;
        let later = Utc::now() + TimeDelta::days(3650);
        assert_eq!(svc.lock_inactive_accounts(later).await.unwrap().len(), 0);
        assert_eq!(svc.inactivity_lock_days(), 0);
        Arc::clone(&svc)
            .run_inactivity_lock(CancellationToken::new(), Duration::from_secs(1))
            .await;
    }

    #[tokio::test]
    async fn sweep_runs_until_cancelled() {
        let (svc, _store, _dir) = service(WINDOW).await;
        let cancel = CancellationToken::new();
        cancel.cancel();
        svc.run_inactivity_lock(cancel, Duration::from_hours(1))
            .await;
    }

    #[tokio::test]
    async fn locked_account_is_refused_everywhere() {
        let (svc, store, _dir) = service(WINDOW).await;
        crate::auth::set_test_hash_cost();
        let hash = crate::auth::hash_password("pw").unwrap();
        let u = store
            .create_user(User {
                username: "idle".into(),
                password_hash: hash,
                ..Default::default()
            })
            .await
            .unwrap();
        let (plain, token_hash) = crate::auth::generate_token().unwrap();
        store
            .create_token(Token {
                user_id: u.id,
                name: "ci".into(),
                hash: token_hash,
                scopes_json: r#"[{"repo":"*","actions":["read"]}]"#.into(),
                ..Default::default()
            })
            .await
            .unwrap();
        let cookie = svc.issue_session("idle", meta::SOURCE_LOCAL, &[]).unwrap();
        let data = svc.codec.decode(&cookie).unwrap();
        assert!(svc.principal_from_token(&plain).await.unwrap().is_some());
        assert!(
            svc.principal_from_session(data.clone())
                .await
                .unwrap()
                .is_some()
        );

        store.lock_inactive_user(u.id).await.unwrap();

        let err = svc.authenticate_local("idle", "pw").await.unwrap_err();
        assert!(matches!(err, Error::AccountInactive), "err = {err}");
        assert!(svc.principal_from_token(&plain).await.unwrap().is_none());
        assert!(svc.principal_from_session(data).await.unwrap().is_none());

        store.set_lockout_enabled(u.id, false).await.unwrap();
        assert!(
            store.get_user(u.id).await.unwrap().inactivity_locked(),
            "turning password lockout off keeps the inactivity lock"
        );
    }
}
