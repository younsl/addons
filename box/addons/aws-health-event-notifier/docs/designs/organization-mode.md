# Organization mode

| Status | Category |
| --- | --- |
| implemented in 0.5.0 | integration |

## Summary

Add an organization mode to the notifier. One release in a delegated administrator account reads AWS Health events for every account in the AWS organization, instead of one release per account. The default stays `account`, so existing deployments do not change.

![One release reports the health events of every account in the organization](../assets/organization-mode.svg)

## Goals

- One release covers every account in the organization.
- Each message names the affected accounts, and an event that hits several accounts posts once.
- Account allow and deny lists, with the same semantics as the other filter lists.
- Reminders, delivery ledger, and leader election work unchanged.
- Switching an existing release to organization mode does not flood the channel.

## Non-goals

- Routing events to a different Slack channel per account.
- Assuming a role in each account. Accounts outside the organization keep their own release.
- Enabling the organizational view or registering the delegated administrator. Both are one-time operator steps.
- An EventBridge push path.

## Prerequisites

One-time setup in the management account, plus a [Business Support+, Enterprise Support, or Unified Operations plan](https://docs.aws.amazon.com/awssupport/latest/user/aws-support-plans.html) on the account the pod runs in. Member accounts need no change.

| Step | Where |
| --- | --- |
| Enable all features in AWS Organizations | Management account |
| [Enable the organizational view](https://docs.aws.amazon.com/health/latest/ug/enable-organizational-view.html) | Management account |
| [Register the delegated administrator](https://docs.aws.amazon.com/health/latest/ug/register-a-delegated-administrator.html) for `health.amazonaws.com` | Management account |
| Business Support+, Enterprise Support, or Unified Operations plan | Account the pod runs in |

## API constraints

These come from the [AWS Health API reference](https://docs.aws.amazon.com/health/latest/APIReference/Welcome.html) and shape the design.

| Operation | Constraint | Consequence |
| --- | --- | --- |
| `DescribeEventsForOrganization` | Returns `eventScopeCode` but no account ID | Accounts need a second call |
| `DescribeAffectedAccountsForOrganization` | One event ARN per request, empty for a `PUBLIC` event | Called only for `ACCOUNT_SPECIFIC` events that pass the other filters |
| `DescribeEventDetailsForOrganization` | Account ID required for `ACCOUNT_SPECIFIC`, rejected for `PUBLIC`. 10 event and account pairs per request | The request shape depends on the scope code |
| `DescribeAffectedEntitiesForOrganization` | Event ARN and account ID required. 10 pairs per request | Accounts are batched by 10. `PUBLIC` events skip the call |
| `DescribeHealthServiceStatusForOrganization` | Management account only | Cannot serve as the startup check |

`DescribeEventTypes` has no organization variant and is still used for filter validation.

## Data flow

Each poll cycle, for every event the ledger has not recorded:

1. List summaries with `DescribeEventsForOrganization`, using the same time window, status, service, and category filters as today.
2. Evaluate the category, service, region, and event code lists on the summary. A dropped event costs no further call.
3. For an `ACCOUNT_SPECIFIC` event, list the affected accounts and apply the account lists.
4. Fetch the description and the affected entities for the remaining accounts.
5. Deliver through the existing ledger flow.

Account mode keeps its current order, which fetches details before filtering. The reminder path runs steps 3 and 4 only when a reminder is due and not yet recorded, so an upcoming event does not trigger account lookups every cycle.

### Description

The description is requested for up to 10 of the remaining accounts in one call, and the first success is used. If every pair fails, the event is retried next cycle, as a failed `DescribeEventDetails` is today.

### Affected entities

Best effort, as today. A failed call logs a warning and the message goes out without the resources.

## Event model

`HealthEvent.account` was always `None`, and the message took its account label from STS at startup. An enum replaces it:

```rust
pub enum AffectedAccounts {
    /// Account mode. The message uses the label resolved at startup.
    Own,
    /// A public event, not tied to an account.
    Public,
    Specific(Vec<AccountRef>),
}

pub struct AccountRef {
    pub id: String,
    pub name: Option<String>,
}
```

`EventSummary` gains the scope code, and `AffectedEntity` gains an optional account ID. The organization calls live in `src/aws/health/organization.rs`, and `HealthClient` picks the variant from its mode, so the poller has one code path.

## Account names

Names come from `organizations:ListAccounts`, which a delegated administrator may call. This adds the `aws-sdk-organizations` crate.

- Loaded when the first event needs a name, and cached in memory. Only the ID and name are kept, never the email.
- Reloaded when an unknown account ID appears, at most once per hour.
- A failure is not fatal. Messages show the account ID alone.

## Account filter

`allowAccounts` and `denyAccounts` take 12-digit account IDs. Empty allow means allow all, and deny wins.

- The lists select accounts within an event. An event for accounts A and B with B denied posts for A only, including its entities.
- An event with no account left is recorded as `skipped` and counted under a new `no_allowed_account` reason on `aws_health_event_filtered_total`.
- `PUBLIC` events carry no account and always pass, matching how [region filtering](region-filtering.md#missing-region) treats a missing region. Use the region and service lists to narrow them.
- The lists are never sent to AWS. The API filter cannot express a deny list, and it is not documented whether `awsAccountIds` also removes `PUBLIC` events.

## Ledger

The key stays the event ARN, so an event posts once per update however many accounts it affects, and the ConfigMap does not grow with the number of accounts.

### Mode change

A ledger written in account mode holds a cursor. Resuming from it in organization mode would post up to 24 hours of events from every other account. The ledger therefore records its mode, and a missing field reads as `account`. A mismatch at claim time clears the cursor and the entries, which makes the next cycle a cold start with `coldStartSuppress` applied.

### Late events

The poll window filters on `lastUpdatedTime`. An event that reaches the organizational view later than the 5 minute overlap falls behind the cursor and is lost without a trace. AWS does not document this delay, so organization mode uses a 1 hour overlap. The ledger drops the repeats, and only the list call grows.

The cold start window becomes the longer of `initialLookbackSeconds` and the overlap. Otherwise the second cycle would reach past the suppressed window and post old events.

## Slack message

| Part | Account mode | Organization mode |
| --- | --- | --- |
| Account field | Alias and ID | Names and IDs, first 10, then a count of the rest. `Public event` for a `PUBLIC` event |
| Intro line | for your account | for your organization |
| Affected resources | First 20 | First 20, grouped by account |
| Event link | The event in the account dashboard | AWS Health console, without the event ID |

The Kubernetes Event message gains the number of affected accounts.

## Configuration

| Env | Value | Default | Description |
| --- | --- | --- | --- |
| `OPERATION_MODE` | `operationMode` | `account` | `account` or `organization` |
| `ALLOW_ACCOUNTS` | `filter.allowAccounts` | empty | Account IDs to keep |
| `DENY_ACCOUNTS` | `filter.denyAccounts` | empty | Account IDs to drop |

```yaml
replicaCount: 2

leaderElection:
  enabled: true

operationMode: organization

filter:
  denyAccounts:
    - "123456789012"
```

`values.schema.json` accepts account IDs only as strings matching `^[0-9]{12}$`. An unquoted ID is a YAML number, and one with a leading zero would lose digits.

One release now carries the alerts of every account, so two replicas with leader election are recommended.

## IAM

The pod gets its role through [EKS Pod Identity](https://docs.aws.amazon.com/eks/latest/userguide/pod-identities.html), as in account mode. The role lives in the delegated administrator account, so no cross-account role is needed. Organization mode replaces its policy:

```json
{
  "Version": "2012-10-17",
  "Statement": [
    {
      "Sid": "AwsHealthOrganizationRead",
      "Effect": "Allow",
      "Action": [
        "health:DescribeEventsForOrganization",
        "health:DescribeAffectedAccountsForOrganization",
        "health:DescribeEventDetailsForOrganization",
        "health:DescribeAffectedEntitiesForOrganization",
        "health:DescribeEventTypes",
        "organizations:ListAccounts"
      ],
      "Resource": "*"
    }
  ]
}
```

The four organization actions list `organizations:ListAccounts` as a dependent action and support no resource-level permissions. The role can read the health events and resource identifiers of every account, so associate it with this ServiceAccount only.

## Startup

Startup aborts with a clear message when:

- An account list is set in account mode, where it would have no effect.
- An account ID is not 12 digits.
- A `DescribeEventsForOrganization` call for one result fails. The log carries the service error code, such as `SubscriptionRequiredException` or `AccessDeniedException`, and points to the prerequisites.

## Send subcommand

`send` takes the same `OPERATION_MODE`. Picking from the list works as in the daemon. With `--arn`, the scope code is unknown, so it is read from the `DescribeAffectedAccountsForOrganization` response. Account lists are bypassed, like the other filters.

## Testing

- Unit, with the replayed HTTP transport: `PUBLIC` and `ACCOUNT_SPECIFIC` request shapes, batching at 10 and 11 accounts, partial and full detail failures, account pagination.
- Filter: deny wins, partial match keeps the rest, no account left, `PUBLIC` passes.
- Ledger: a payload without a mode reads as `account`, a mode change cold-starts, the same mode resumes.
- Poller: 1 hour overlap posts no duplicates, the cold start window covers the overlap, a filtered event makes no account call.
- Emulator: only the failure path, since every AWS Health call there returns `SubscriptionRequiredException`.

## Rollout

1. Finish the [prerequisites](#prerequisites) and confirm that `aws health describe-events-for-organization` returns events from the delegated administrator account.
2. Install one release with `operationMode: organization`, posting to a test channel.
3. Compare it with the existing releases until each account has had an event in both.
4. Point it at the real channel and remove the releases of the covered accounts.

Rolling back is reinstalling the account releases. They cold-start and post nothing old.

## To verify against the real API

The documentation does not settle these. Check them before the first release.

| Question | If the assumption is wrong |
| --- | --- |
| Does `lastUpdatedTime` advance when an account is added to an existing event? | The added account is never reported, and the ledger must track accounts per event |
| How late do events appear in the organizational view? | Adjust the 1 hour overlap |
| Does an account ID mismatch land in `failedSet` or fail the whole request? | One bad account must not block the others, so request accounts one at a time |
| What is the console link format for an organization event? | None. Messages link to the console home until the format is known |

## Alternatives

- **EventBridge in the delegated administrator account**: no pod to run, but it needs rules per region and loses reminders and the delivery ledger.
- **Assume a role in each account**: works without the management account, but every account needs its own role and a Business Support+, Enterprise Support, or Unified Operations plan.
- **One message per affected account**: simpler messages, but a single event across many accounts floods the channel.

## Conclusion

Organization mode swaps the AWS Health calls and adds an account dimension to the filter and the message, while delivery stays as it is. The main risks are flooding on the mode change, handled by recording the mode in the ledger, and late events, handled by a wider overlap. The real API checks come first, because the first one can change the ledger key.
