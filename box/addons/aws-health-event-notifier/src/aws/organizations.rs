//! Account names from AWS Organizations, cached in memory.
//!
//! Best effort: an account whose name cannot be resolved is shown by ID.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use aws_sdk_organizations::Client;
use aws_sdk_organizations::error::DisplayErrorContext;
use tokio::sync::Mutex;
use tracing::{debug, warn};

use crate::health::AccountRef;

const RELOAD_INTERVAL: Duration = Duration::from_hours(1);

#[derive(Default)]
struct Cache {
    names: HashMap<String, String>,
    last_attempt: Option<Instant>,
}

pub struct AccountDirectory {
    client: Client,
    reload_interval: Duration,
    cache: Mutex<Cache>,
}

impl AccountDirectory {
    pub fn new(client: Client) -> Self {
        Self {
            client,
            reload_interval: RELOAD_INTERVAL,
            cache: Mutex::default(),
        }
    }

    /// Attaches names to account IDs. An unknown ID reloads the directory, at
    /// most once per `reload_interval`.
    pub async fn resolve(&self, ids: Vec<String>) -> Vec<AccountRef> {
        let mut cache = self.cache.lock().await;
        let stale = cache
            .last_attempt
            .is_none_or(|at| at.elapsed() >= self.reload_interval);
        if stale && ids.iter().any(|id| !cache.names.contains_key(id)) {
            cache.last_attempt = Some(Instant::now());
            match self.list_names().await {
                Ok(names) => cache.names = names,
                Err(e) => warn!(error = %e, "failed to list account names; showing account IDs"),
            }
        }
        let refs = ids
            .into_iter()
            .map(|id| AccountRef {
                name: cache.names.get(&id).cloned(),
                id,
            })
            .collect();
        drop(cache);
        refs
    }

    async fn list_names(&self) -> anyhow::Result<HashMap<String, String>> {
        let mut pages = self.client.list_accounts().into_paginator().send();
        let mut names = HashMap::new();
        while let Some(page) = pages.next().await {
            let page = page
                .map_err(|e| anyhow::anyhow!("list_accounts page: {}", DisplayErrorContext(&e)))?;
            for account in page.accounts.unwrap_or_default() {
                if let (Some(id), Some(name)) = (account.id, account.name) {
                    names.insert(id, name);
                }
            }
        }
        debug!(count = names.len(), "loaded account names");
        Ok(names)
    }
}

#[cfg(test)]
pub mod test_support {
    use aws_sdk_organizations::config::{BehaviorVersion, Credentials, Region};
    use aws_smithy_http_client::test_util::StaticReplayClient;

    use super::{AccountDirectory, Client};
    use crate::aws::health::test_support::replay_http;

    /// A directory over a replayed `ListAccounts`, one response per request.
    pub fn directory(responses: Vec<(u16, String)>) -> (AccountDirectory, StaticReplayClient) {
        let http_client = replay_http(responses);
        let conf = aws_sdk_organizations::Config::builder()
            .behavior_version(BehaviorVersion::latest())
            .region(Region::new("us-east-1"))
            .credentials_provider(Credentials::for_tests())
            .http_client(http_client.clone())
            .build();
        (AccountDirectory::new(Client::from_conf(conf)), http_client)
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::directory;
    use super::*;

    const DENIED: &str = r#"{"__type":"AccessDeniedException","Message":"denied"}"#;

    fn page(accounts: &[(&str, &str)], next: Option<&str>) -> (u16, String) {
        let accounts: Vec<_> = accounts
            .iter()
            .map(|(id, name)| serde_json::json!({"Id": id, "Name": name, "Email": "a@example.com"}))
            .collect();
        let mut body = serde_json::json!({"Accounts": accounts});
        if let Some(next) = next {
            body["NextToken"] = next.into();
        }
        (200, body.to_string())
    }

    fn labels(refs: &[AccountRef]) -> Vec<String> {
        refs.iter().map(AccountRef::label).collect()
    }

    #[tokio::test]
    async fn names_come_from_every_page_and_are_cached() {
        let (dir, http) = directory(vec![
            page(&[("111111111111", "dev")], Some("next")),
            page(&[("222222222222", "prod")], None),
        ]);
        let ids = vec!["111111111111".to_string(), "222222222222".to_string()];
        let expected = ["dev (111111111111)", "prod (222222222222)"];
        assert_eq!(labels(&dir.resolve(ids.clone()).await), expected);
        assert_eq!(labels(&dir.resolve(ids).await), expected);
        assert_eq!(http.actual_requests().count(), 2);
    }

    #[tokio::test]
    async fn unknown_id_reloads_only_after_the_interval() {
        let (mut dir, http) = directory(vec![
            page(&[("111111111111", "dev")], None),
            page(&[("111111111111", "dev"), ("222222222222", "prod")], None),
        ]);
        dir.resolve(vec!["111111111111".into()]).await;
        let unknown = dir.resolve(vec!["222222222222".into()]).await;
        assert_eq!(labels(&unknown), ["222222222222"]);
        assert_eq!(http.actual_requests().count(), 1);

        dir.reload_interval = Duration::ZERO;
        let known = dir.resolve(vec!["222222222222".into()]).await;
        assert_eq!(labels(&known), ["prod (222222222222)"]);
    }

    #[tokio::test]
    async fn failure_falls_back_to_the_id_without_hammering() {
        let (dir, http) = directory(vec![(400, DENIED.into())]);
        for _ in 0..2 {
            let refs = dir.resolve(vec!["111111111111".into()]).await;
            assert_eq!(labels(&refs), ["111111111111"]);
        }
        assert_eq!(http.actual_requests().count(), 1);
    }
}
