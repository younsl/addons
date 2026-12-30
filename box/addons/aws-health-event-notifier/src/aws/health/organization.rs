//! Organization mode: the `*ForOrganization` operations, called from a
//! delegated administrator account.
//!
//! `DescribeEventsForOrganization` returns no account IDs, so the accounts of an
//! event come from a second call. The detail and entity calls require an account
//! ID for an account-specific event, and the detail call rejects one for a
//! public event.

use anyhow::Context;
use aws_sdk_health::types::{
    DateTimeRange, EntityAccountFilter, EventAccountFilter, EventScopeCode, EventStatusCode,
    EventTypeCategory, OrganizationEventFilter,
};
use tracing::warn;

use super::{Details, EventScope, EventSummary, HealthClient, from_smithy, sdk_error};
use crate::health::{AccountRef, AffectedAccounts, AffectedEntity};

/// Most event and account pairs one detail or entity request takes.
const MAX_PAIRS: usize = 10;

/// Which timestamp of an event a listing is bounded by.
pub(super) enum Window {
    LastUpdated(DateTimeRange),
    Start(DateTimeRange),
}

const fn event_scope(code: Option<&EventScopeCode>) -> Option<EventScope> {
    match code {
        Some(EventScopeCode::Public) => Some(EventScope::Public),
        Some(EventScopeCode::AccountSpecific) => Some(EventScope::AccountSpecific),
        _ => None,
    }
}

impl HealthClient {
    /// Fails when this account cannot read the organizational view. The status
    /// API works from the management account only, so this lists one event.
    pub async fn check_organization_access(&self) -> anyhow::Result<()> {
        if self.mode().is_account() {
            return Ok(());
        }
        self.client
            .describe_events_for_organization()
            .max_results(1)
            .send()
            .await
            .map_err(|e| sdk_error("describe_events_for_organization", &e))
            .context(
                "organization mode needs the AWS Health organizational view, this account registered as its delegated administrator, and a Support plan that includes the AWS Health API",
            )?;
        Ok(())
    }

    pub(super) async fn list_organization_events(
        &self,
        window: Window,
        statuses: &[EventStatusCode],
        services: &[String],
        categories: &[String],
    ) -> anyhow::Result<Vec<EventSummary>> {
        let mut filter = OrganizationEventFilter::builder();
        filter = match window {
            Window::LastUpdated(range) => filter.last_updated_time(range),
            Window::Start(range) => filter.start_time(range),
        };
        for s in services.iter().filter(|s| !s.is_empty()) {
            filter = filter.services(s.clone());
        }
        for c in categories.iter().filter(|c| !c.is_empty()) {
            filter = filter.event_type_categories(EventTypeCategory::from(c.as_str()));
        }
        for status in statuses {
            filter = filter.event_status_codes(status.clone());
        }

        let mut stream = self
            .client
            .describe_events_for_organization()
            .filter(filter.build())
            .into_paginator()
            .items()
            .send();
        let mut out = Vec::new();
        while let Some(item) = stream.next().await {
            let event =
                item.map_err(|e| sdk_error("describe_events_for_organization page failed", &e))?;
            out.push(EventSummary {
                scope: event_scope(event.event_scope_code.as_ref()),
                arn: event.arn.unwrap_or_default(),
                service: event.service,
                event_type_code: event.event_type_code,
                event_type_category: event.event_type_category.map(|c| c.as_str().to_string()),
                region: event.region,
                start_time: event.start_time.and_then(from_smithy),
                end_time: event.end_time.and_then(from_smithy),
                last_updated_time: event.last_updated_time.and_then(from_smithy),
                status_code: event.status_code.map(|s| s.as_str().to_string()),
            });
        }
        Ok(out)
    }

    /// Accounts an event affects. `Own` in account mode, without a call.
    pub async fn affected_accounts(
        &self,
        summary: &EventSummary,
    ) -> anyhow::Result<AffectedAccounts> {
        let Some(directory) = &self.directory else {
            return Ok(AffectedAccounts::Own);
        };
        if summary.scope == Some(EventScope::Public) {
            return Ok(AffectedAccounts::Public);
        }
        let mut pages = self
            .client
            .describe_affected_accounts_for_organization()
            .event_arn(summary.arn.clone())
            .into_paginator()
            .send();
        let mut ids = Vec::new();
        while let Some(page) = pages.next().await {
            let page =
                page.map_err(|e| sdk_error("describe_affected_accounts_for_organization", &e))?;
            if event_scope(page.event_scope_code.as_ref()) == Some(EventScope::Public) {
                return Ok(AffectedAccounts::Public);
            }
            ids.extend(page.affected_accounts.unwrap_or_default());
        }
        // An error is retried next cycle, while an empty list would drop the event for good.
        anyhow::ensure!(!ids.is_empty(), "no affected account returned");
        ids.sort_unstable();
        ids.dedup();
        Ok(AffectedAccounts::Specific(directory.resolve(ids).await))
    }

    /// Details from the first account that returns them.
    pub(super) async fn organization_details(
        &self,
        arn: &str,
        accounts: &[AccountRef],
    ) -> anyhow::Result<Details> {
        let mut request = self
            .client
            .describe_event_details_for_organization()
            .locale(self.locale.clone());
        if accounts.is_empty() {
            request = request.organization_event_detail_filters(
                EventAccountFilter::builder().event_arn(arn).build()?,
            );
        }
        for account in accounts.iter().take(MAX_PAIRS) {
            request = request.organization_event_detail_filters(
                EventAccountFilter::builder()
                    .event_arn(arn)
                    .aws_account_id(&account.id)
                    .build()?,
            );
        }
        let out = request
            .send()
            .await
            .map_err(|e| sdk_error("describe_event_details_for_organization", &e))?;
        if let Some(found) = out.successful_set.unwrap_or_default().into_iter().next() {
            return Ok(Details {
                event: found.event,
                descriptions: found.event_description.into_iter().collect(),
            });
        }
        let reason = out
            .failed_set
            .unwrap_or_default()
            .into_iter()
            .next()
            .map_or_else(
                || "empty response".to_string(),
                |f| {
                    format!(
                        "{}: {}",
                        f.error_name.unwrap_or_default(),
                        f.error_message.unwrap_or_default()
                    )
                },
            );
        anyhow::bail!("describe_event_details_for_organization returned no details: {reason}")
    }

    /// Affected entities of every account, sorted by account. A failed batch is
    /// logged and skipped, so one account cannot hide the others.
    pub(super) async fn organization_entities(
        &self,
        arn: &str,
        accounts: &[AccountRef],
    ) -> anyhow::Result<Vec<AffectedEntity>> {
        let mut out = Vec::new();
        for batch in accounts.chunks(MAX_PAIRS) {
            let mut request = self.client.describe_affected_entities_for_organization();
            for account in batch {
                request = request.organization_entity_account_filters(
                    EntityAccountFilter::builder()
                        .event_arn(arn)
                        .aws_account_id(&account.id)
                        .build()?,
                );
            }
            let mut pages = request.into_paginator().send();
            while let Some(page) = pages.next().await {
                let page = match page {
                    Ok(page) => page,
                    Err(e) => {
                        let e = sdk_error("describe_affected_entities_for_organization", &e);
                        warn!(arn = %arn, error = %e, "failed to fetch affected entities");
                        break;
                    }
                };
                for failed in page.failed_set.unwrap_or_default() {
                    warn!(
                        arn = %arn,
                        account = failed.aws_account_id.as_deref().unwrap_or("?"),
                        error = failed.error_name.as_deref().unwrap_or("?"),
                        "no affected entities for account"
                    );
                }
                out.extend(
                    page.entities
                        .unwrap_or_default()
                        .into_iter()
                        .map(|e| AffectedEntity {
                            entity_value: e.entity_value,
                            status: e.status_code.map(|s| s.as_str().to_string()),
                            account: e.aws_account_id,
                        }),
                );
            }
        }
        out.sort_by(|a, b| a.account.cmp(&b.account));
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use aws_smithy_http_client::test_util::StaticReplayClient;
    use chrono::{Duration, Utc};
    use serde_json::{Value, json};

    use super::*;
    use crate::aws::health::test_support::{SUBSCRIPTION_REQUIRED, replay_responses};
    use crate::aws::organizations::test_support::directory;

    const DETAILS: &str = r#"{"successfulSet":[{"awsAccountId":"000000000000","event":{"arn":"arn:1","service":"EC2"},"eventDescription":{"latestDescription":"hello"}}],"failedSet":[]}"#;
    const NO_ENTITIES: &str = r#"{"entities":[]}"#;

    fn organization(responses: Vec<(u16, String)>) -> (HealthClient, StaticReplayClient) {
        let (client, http) = replay_responses(responses);
        let (names, _) = directory(vec![(
            200,
            r#"{"Accounts":[{"Id":"000000000000","Name":"dev"}]}"#.into(),
        )]);
        let hc = HealthClient::from_client(client, "en").with_organization(names);
        (hc, http)
    }

    fn ok(bodies: &[&str]) -> Vec<(u16, String)> {
        bodies.iter().map(|b| (200, (*b).to_string())).collect()
    }

    fn summary(scope: Option<EventScope>) -> EventSummary {
        EventSummary {
            scope,
            arn: "arn:1".into(),
            service: None,
            event_type_code: None,
            event_type_category: None,
            region: None,
            start_time: None,
            end_time: None,
            last_updated_time: None,
            status_code: None,
        }
    }

    fn specific(count: usize) -> AffectedAccounts {
        let refs = (0..count).map(|i| AccountRef {
            id: format!("{i:012}"),
            name: None,
        });
        AffectedAccounts::Specific(refs.collect())
    }

    /// Operation name and JSON body of every request sent.
    fn requests(http: &StaticReplayClient) -> Vec<(String, Value)> {
        http.actual_requests()
            .map(|r| {
                let target = r.headers().get("x-amz-target").unwrap();
                let operation = target.rsplit('.').next().unwrap().to_string();
                let body = serde_json::from_slice(r.body().bytes().unwrap()).unwrap();
                (operation, body)
            })
            .collect()
    }

    #[tokio::test]
    async fn listing_maps_the_scope_and_sends_the_filters() {
        let body = r#"{"events":[
            {"arn":"arn:1","service":"EC2","eventTypeCode":"X","eventTypeCategory":"issue","eventScopeCode":"ACCOUNT_SPECIFIC","region":"us-east-1","startTime":1.7e9,"lastUpdatedTime":1.72e9,"statusCode":"open"},
            {"arn":"arn:2","eventScopeCode":"PUBLIC"},
            {"arn":"arn:3","eventScopeCode":"NONE"}]}"#;
        let (hc, http) = organization(ok(&[body]));
        let now = Utc::now();
        let services = ["EC2".to_string(), String::new()];
        let out = hc
            .list_events(now - Duration::hours(1), now, &services, &["issue".into()])
            .await
            .unwrap();
        let scopes: Vec<_> = out.iter().map(|e| e.scope).collect();
        assert_eq!(
            scopes,
            [
                Some(EventScope::AccountSpecific),
                Some(EventScope::Public),
                None
            ]
        );
        assert_eq!(out[0].service.as_deref(), Some("EC2"));
        assert!(out[0].last_updated_time.is_some());

        let (operation, body) = requests(&http).remove(0);
        assert_eq!(operation, "DescribeEventsForOrganization");
        let filter = &body["filter"];
        assert_eq!(filter["services"], json!(["EC2"]));
        assert_eq!(filter["eventTypeCategories"], json!(["issue"]));
        assert_eq!(filter["eventStatusCodes"], json!(["open", "upcoming"]));
        assert!(filter["lastUpdatedTime"]["from"].is_number());
    }

    #[tokio::test]
    async fn upcoming_listing_is_bounded_by_start_time() {
        let (hc, http) = organization(ok(&[r#"{"events":[]}"#]));
        hc.list_upcoming(Duration::hours(24), &[], &[])
            .await
            .unwrap();
        let filter = &requests(&http)[0].1["filter"];
        assert!(filter["startTime"]["to"].is_number());
        assert_eq!(filter["eventStatusCodes"], json!(["upcoming"]));
    }

    #[tokio::test]
    async fn accounts_come_from_every_page_with_names() {
        let (hc, http) = organization(ok(&[
            r#"{"eventScopeCode":"ACCOUNT_SPECIFIC","affectedAccounts":["111111111111"],"nextToken":"next"}"#,
            r#"{"eventScopeCode":"ACCOUNT_SPECIFIC","affectedAccounts":["000000000000","111111111111"]}"#,
        ]));
        let accounts = hc
            .affected_accounts(&summary(Some(EventScope::AccountSpecific)))
            .await
            .unwrap();
        let AffectedAccounts::Specific(accounts) = accounts else {
            panic!("expected accounts");
        };
        let labels: Vec<_> = accounts.iter().map(AccountRef::label).collect();
        assert_eq!(labels, ["dev (000000000000)", "111111111111"]);
        assert_eq!(requests(&http).len(), 2);
    }

    #[tokio::test]
    async fn public_event_needs_no_account_call() {
        let (hc, http) = organization(vec![]);
        let accounts = hc
            .affected_accounts(&summary(Some(EventScope::Public)))
            .await;
        assert_eq!(accounts.unwrap(), AffectedAccounts::Public);
        assert_eq!(requests(&http), []);
    }

    #[tokio::test]
    async fn missing_accounts_are_an_error_so_the_event_is_retried() {
        let (hc, _) = organization(ok(&[r#"{"affectedAccounts":[]}"#]));
        let err = hc.affected_accounts(&summary(None)).await.unwrap_err();
        assert!(err.to_string().contains("no affected account"));
    }

    #[tokio::test]
    async fn public_event_is_hydrated_without_an_account_id() {
        let (hc, http) = organization(ok(&[DETAILS]));
        let event = hc
            .hydrate(summary(None), AffectedAccounts::Public)
            .await
            .unwrap();
        assert_eq!(event.detail.description(), Some("hello"));
        assert!(event.detail.affected_entities.is_empty());
        let sent = requests(&http);
        assert_eq!(sent.len(), 1);
        assert_eq!(
            sent[0].1["organizationEventDetailFilters"],
            json!([{"eventArn": "arn:1"}])
        );
    }

    #[tokio::test]
    async fn accounts_are_batched_by_ten() {
        for (count, entity_calls) in [(10, 1), (11, 2)] {
            let mut bodies = vec![DETAILS];
            bodies.extend(vec![NO_ENTITIES; entity_calls]);
            let (hc, http) = organization(ok(&bodies));
            hc.hydrate(summary(None), specific(count)).await.unwrap();
            let sent = requests(&http);
            assert_eq!(sent.len(), 1 + entity_calls, "{count} accounts");
            let pairs = |body: &Value, key: &str| body[key].as_array().unwrap().len();
            assert_eq!(pairs(&sent[0].1, "organizationEventDetailFilters"), 10);
            let entities: usize = sent[1..]
                .iter()
                .map(|(_, body)| pairs(body, "organizationEntityAccountFilters"))
                .sum();
            assert_eq!(entities, count);
        }
    }

    #[tokio::test]
    async fn failed_entity_batch_keeps_the_others_sorted_by_account() {
        let entities = r#"{"entities":[
            {"entityValue":"i-2","awsAccountId":"000000000012","statusCode":"IMPAIRED"},
            {"entityValue":"i-1","awsAccountId":"000000000011"}],
            "failedSet":[{"awsAccountId":"000000000010","errorName":"X"}]}"#;
        let (hc, _) = organization(vec![
            (200, DETAILS.into()),
            (400, SUBSCRIPTION_REQUIRED.into()),
            (200, entities.into()),
        ]);
        let event = hc.hydrate(summary(None), specific(13)).await.unwrap();
        let values: Vec<_> = event
            .detail
            .affected_entities
            .iter()
            .map(|e| e.entity_value.as_deref().unwrap())
            .collect();
        assert_eq!(values, ["i-1", "i-2"]);
    }

    #[tokio::test]
    async fn details_fail_only_when_every_account_fails() {
        let partial = DETAILS.replace(
            r#""failedSet":[]"#,
            r#""failedSet":[{"awsAccountId":"000000000001","errorName":"X","errorMessage":"m"}]"#,
        );
        let (hc, _) = organization(ok(&[&partial, NO_ENTITIES]));
        assert!(hc.hydrate(summary(None), specific(2)).await.is_ok());

        let (hc, _) = organization(ok(&[
            r#"{"successfulSet":[],"failedSet":[{"errorName":"X","errorMessage":"m"}]}"#,
        ]));
        let err = hc.hydrate(summary(None), specific(2)).await.unwrap_err();
        assert!(err.to_string().ends_with("no details: X: m"), "{err}");

        let (hc, _) = organization(ok(&["{}"]));
        let err = hc.hydrate(summary(None), specific(1)).await.unwrap_err();
        assert!(err.to_string().ends_with("empty response"), "{err}");
    }

    #[tokio::test]
    async fn access_check_names_the_cause_and_the_prerequisites() {
        let (hc, _) = organization(vec![(400, SUBSCRIPTION_REQUIRED.into())]);
        let msg = format!("{:#}", hc.check_organization_access().await.unwrap_err());
        assert!(msg.contains("delegated administrator"), "{msg}");
        assert!(msg.contains("SubscriptionRequiredException"), "{msg}");

        let (hc, http) = organization(ok(&[r#"{"events":[]}"#]));
        hc.check_organization_access().await.unwrap();
        assert_eq!(requests(&http)[0].1["maxResults"], 1);
    }

    #[tokio::test]
    async fn account_mode_makes_no_organization_call() {
        let (client, http) = replay_responses(vec![]);
        let hc = HealthClient::from_client(client, "en");
        hc.check_organization_access().await.unwrap();
        let accounts = hc.affected_accounts(&summary(None)).await.unwrap();
        assert_eq!(accounts, AffectedAccounts::Own);
        assert_eq!(requests(&http), []);
    }
}
