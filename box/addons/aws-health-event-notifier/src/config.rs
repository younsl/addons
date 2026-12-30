use std::time::Duration;

use clap::{Args, Parser, Subcommand};
use secrecy::SecretString;

use crate::error::{AppError, AppResult};
use crate::health::OperationMode;

/// Polls the AWS Health API and forwards events to Slack.
#[derive(Debug, Parser)]
#[command(name = "aws-health-event-notifier", version, about)]
pub struct Cli {
    #[command(flatten)]
    pub slack: SlackArgs,

    #[command(flatten)]
    pub logging: LoggingArgs,

    /// Subcommand. Defaults to `run` (poll daemon) when omitted.
    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Run the poll daemon (default).
    Run(Box<RunArgs>),
    /// Interactively pick recent AWS Health events and send them to Slack.
    /// Bypasses dedup and category/service filters — operator decides.
    Send(Box<SendArgs>),
}

#[derive(Debug, Args)]
#[allow(clippy::struct_field_names)] // env-var-derived prefix
pub struct SlackArgs {
    /// Slack Incoming Webhook URL.
    #[arg(long, env = "SLACK_WEBHOOK_URL")]
    pub slack_webhook_url: SecretString,

    /// Default Slack channel override.
    #[arg(long, env = "SLACK_CHANNEL")]
    pub slack_channel: Option<String>,

    /// Username shown in Slack messages.
    #[arg(
        long,
        env = "SLACK_USERNAME",
        default_value = "AWS Health Event Notifier"
    )]
    pub slack_username: String,

    /// Emoji used as the bot avatar.
    #[arg(long, env = "SLACK_ICON_EMOJI", default_value = ":cloud:")]
    pub slack_icon_emoji: String,

    /// Slack request timeout in seconds.
    #[arg(long, env = "SLACK_TIMEOUT_SECS", default_value_t = 10)]
    pub slack_timeout_secs: u64,
}

#[derive(Debug, Args)]
pub struct LoggingArgs {
    /// Log level filter.
    #[arg(long, env = "LOG_LEVEL", default_value = "info", global = true)]
    pub log_level: String,

    /// Emit logs as JSON.
    #[arg(long, env = "LOG_JSON", default_value_t = false, global = true)]
    pub log_json: bool,
}

#[derive(Debug, Args)]
pub struct RunArgs {
    /// Bind address for the admin (health + metrics) HTTP server.
    #[arg(long, env = "ADMIN_ADDR", default_value = "0.0.0.0:8081")]
    pub admin_addr: String,

    #[command(flatten)]
    pub k8s: K8sArgs,

    #[command(flatten)]
    pub leader_election: LeaderElectionArgs,

    /// Read events for this account, or for every account in the AWS
    /// organization. `organization` requires a delegated administrator account.
    #[arg(long, env = "OPERATION_MODE", value_enum, default_value_t)]
    pub operation_mode: OperationMode,

    /// Poll interval against the AWS Health API.
    #[arg(long, env = "POLL_INTERVAL_SECS", default_value_t = 60)]
    pub poll_interval_secs: u64,

    /// Initial lookback window on cold start.
    #[arg(long, env = "INITIAL_LOOKBACK_SECS", default_value_t = 3600)]
    pub initial_lookback_secs: u64,

    /// When true, first poll only populates dedup without sending to Slack.
    #[arg(long, env = "COLD_START_SUPPRESS", default_value_t = true)]
    pub cold_start_suppress: bool,

    /// Locale passed to `DescribeEventDetails` (e.g., en, ja, zh).
    #[arg(long, env = "EVENT_LOCALE", default_value = "en")]
    pub event_locale: String,

    /// Comma-separated `eventTypeCategory` values to allow. Empty = allow all.
    #[arg(long, env = "ALLOW_CATEGORIES", value_delimiter = ',', num_args = 0..)]
    pub allow_categories: Vec<String>,

    /// Comma-separated `eventTypeCategory` values to deny.
    #[arg(long, env = "DENY_CATEGORIES", value_delimiter = ',', num_args = 0..)]
    pub deny_categories: Vec<String>,

    /// Comma-separated AWS service codes to allow (case-insensitive).
    #[arg(long, env = "ALLOW_SERVICES", value_delimiter = ',', num_args = 0..)]
    pub allow_services: Vec<String>,

    /// Comma-separated AWS service codes to deny.
    #[arg(long, env = "DENY_SERVICES", value_delimiter = ',', num_args = 0..)]
    pub deny_services: Vec<String>,

    /// Comma-separated AWS region codes to allow (case-insensitive).
    /// Empty = allow all. `global` is always allowed unless denied, so
    /// global-scope events survive a narrow allow list.
    #[arg(long, env = "ALLOW_REGIONS", value_delimiter = ',', num_args = 0..)]
    pub allow_regions: Vec<String>,

    /// Comma-separated AWS region codes to deny (wins over allow). Drops events
    /// from a region the account does not run in without silencing the same
    /// event type where it matters.
    #[arg(long, env = "DENY_REGIONS", value_delimiter = ',', num_args = 0..)]
    pub deny_regions: Vec<String>,

    /// Comma-separated `SERVICE/EVENT_TYPE_CODE` pairs to allow
    /// (case-insensitive). Empty = allow all.
    #[arg(long, env = "ALLOW_EVENT_CODES", value_delimiter = ',', num_args = 0..)]
    pub allow_event_codes: Vec<String>,

    /// Comma-separated `SERVICE/EVENT_TYPE_CODE` pairs to deny (wins over
    /// allow). Drops a specific event type without denying its whole service,
    /// e.g. `VPN/AWS_VPN_REDUNDANCY_LOSS` while still receiving other VPN events.
    #[arg(long, env = "DENY_EVENT_CODES", value_delimiter = ',', num_args = 0..)]
    pub deny_event_codes: Vec<String>,

    /// Comma-separated 12-digit account IDs to allow. Empty = allow all.
    /// Organization mode only.
    #[arg(long, env = "ALLOW_ACCOUNTS", value_delimiter = ',', num_args = 0..)]
    pub allow_accounts: Vec<String>,

    /// Comma-separated 12-digit account IDs to deny (wins over allow). An
    /// event is still sent for its other accounts. Organization mode only.
    #[arg(long, env = "DENY_ACCOUNTS", value_delimiter = ',', num_args = 0..)]
    pub deny_accounts: Vec<String>,

    /// Reminder offsets in hours before `startTime`. Each event whose
    /// `startTime - now` crosses one of these thresholds triggers a Slack
    /// reminder (separate from the initial notification). Empty disables.
    /// Default: 24h.
    #[arg(
        long,
        env = "REMINDER_OFFSETS_HOURS",
        value_delimiter = ',',
        num_args = 0..,
        default_value = "24"
    )]
    pub reminder_offsets_hours: Vec<u32>,
}

impl RunArgs {
    /// Rejects account lists in account mode, where they would be ignored.
    pub fn validate_mode(&self) -> AppResult<()> {
        let has_entry = |list: &[String]| list.iter().any(|v| !v.trim().is_empty());
        if self.operation_mode.is_account()
            && (has_entry(&self.allow_accounts) || has_entry(&self.deny_accounts))
        {
            return Err(AppError::Config(
                "ALLOW_ACCOUNTS and DENY_ACCOUNTS require OPERATION_MODE=organization".into(),
            ));
        }
        Ok(())
    }
}

#[allow(clippy::too_long_first_doc_paragraph)]
/// Kubernetes Event emission. Always on when running in-cluster: it activates
/// automatically once the pod identity is present (injected via the Downward
/// API). Outside a pod (e.g. the `send` subcommand) it is simply skipped.
#[derive(Debug, Args)]
#[allow(clippy::struct_field_names)] // env-var-derived prefix
pub struct K8sArgs {
    /// Notifier pod name (Downward API `metadata.name`). Used as the Event
    /// `involvedObject` and `reportingInstance`. Emission is skipped if unset.
    #[arg(long, env = "POD_NAME")]
    pub pod_name: Option<String>,

    /// Notifier pod namespace (Downward API `metadata.namespace`). The Event
    /// is created in this namespace. Emission is skipped if unset.
    #[arg(long, env = "POD_NAMESPACE")]
    pub pod_namespace: Option<String>,

    /// Notifier pod UID (Downward API `metadata.uid`). Optional — improves
    /// `involvedObject` matching in `kubectl describe`.
    #[arg(long, env = "POD_UID")]
    pub pod_uid: Option<String>,
}

/// Lease-based leader election with a `ConfigMap` delivery ledger, so several
/// replicas can run without posting the same event twice.
#[derive(Debug, Args)]
pub struct LeaderElectionArgs {
    /// Elect one active replica through a Lease. Requires running in-cluster.
    #[arg(
        long = "leader-election",
        env = "LEADER_ELECTION",
        default_value_t = false
    )]
    pub enabled: bool,

    /// Name of the `coordination.k8s.io` Lease used for election.
    #[arg(
        long,
        env = "LEASE_NAME",
        default_value = "aws-health-event-notifier-leader"
    )]
    pub lease_name: String,

    /// Name of the `ConfigMap` holding the delivery ledger.
    #[arg(
        long,
        env = "LEDGER_CONFIGMAP",
        default_value = "aws-health-event-notifier-ledger"
    )]
    pub ledger_configmap: String,

    /// How long a Lease stays valid without renewal before a standby takes it.
    #[arg(long, env = "LEASE_DURATION_SECS", default_value_t = 15)]
    pub lease_duration_secs: u64,

    /// How long the leader keeps acting without a successful renewal.
    #[arg(long, env = "RENEW_DEADLINE_SECS", default_value_t = 10)]
    pub renew_deadline_secs: u64,

    /// Interval between acquire or renew attempts.
    #[arg(long, env = "RETRY_PERIOD_SECS", default_value_t = 2)]
    pub retry_period_secs: u64,
}

impl LeaderElectionArgs {
    pub const fn lease_duration(&self) -> Duration {
        Duration::from_secs(self.lease_duration_secs)
    }

    pub const fn renew_deadline(&self) -> Duration {
        Duration::from_secs(self.renew_deadline_secs)
    }

    pub const fn retry_period(&self) -> Duration {
        Duration::from_secs(self.retry_period_secs)
    }

    /// Requires `0 < retryPeriod < renewDeadline < leaseDuration`, so the
    /// leader stops acting before a standby may take the Lease.
    pub fn validate(&self) -> AppResult<()> {
        if self.retry_period_secs == 0
            || self.retry_period_secs >= self.renew_deadline_secs
            || self.renew_deadline_secs >= self.lease_duration_secs
        {
            return Err(AppError::Config(format!(
                "leader election requires 0 < retry period ({}s) < renew deadline ({}s) < lease duration ({}s)",
                self.retry_period_secs, self.renew_deadline_secs, self.lease_duration_secs
            )));
        }
        Ok(())
    }
}

#[derive(Debug, Args)]
pub struct SendArgs {
    /// Read events for this account, or for every account in the AWS organization.
    #[arg(long, env = "OPERATION_MODE", value_enum, default_value_t)]
    pub operation_mode: OperationMode,

    /// Lookback window for the event list (hours).
    #[arg(long, env = "SEND_LOOKBACK_HOURS", default_value_t = 24)]
    pub lookback_hours: i64,

    /// Locale passed to `DescribeEventDetails` (e.g., en, ja, zh).
    #[arg(long, env = "EVENT_LOCALE", default_value = "en")]
    pub event_locale: String,

    /// Skip the interactive picker and send the given event ARN(s).
    #[arg(long, env = "SEND_ARN", value_delimiter = ',', num_args = 1..)]
    pub arn: Vec<String>,

    /// Optional service filter when listing (e.g., EC2,RDS).
    #[arg(long, env = "SEND_SERVICE", value_delimiter = ',', num_args = 0..)]
    pub service: Vec<String>,

    /// Optional category filter when listing.
    #[arg(long, env = "SEND_CATEGORY", value_delimiter = ',', num_args = 0..)]
    pub category: Vec<String>,

    /// Don't prompt for confirmation before sending.
    #[arg(long, env = "SEND_YES", default_value_t = false)]
    pub yes: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(lease: u64, renew: u64, retry: u64) -> LeaderElectionArgs {
        LeaderElectionArgs {
            enabled: true,
            lease_name: "l".into(),
            ledger_configmap: "c".into(),
            lease_duration_secs: lease,
            renew_deadline_secs: renew,
            retry_period_secs: retry,
        }
    }

    #[test]
    fn leader_election_timing_must_be_ordered() {
        let ok = args(15, 10, 2);
        assert!(ok.validate().is_ok());
        assert_eq!(ok.lease_duration(), Duration::from_secs(15));
        assert_eq!(ok.renew_deadline(), Duration::from_secs(10));
        assert_eq!(ok.retry_period(), Duration::from_secs(2));
        assert!(args(10, 10, 2).validate().is_err());
        assert!(args(15, 10, 10).validate().is_err());
        assert!(args(15, 10, 0).validate().is_err());
    }

    fn run_args(extra: &[&str]) -> RunArgs {
        let base = ["ahen", "--slack-webhook-url", "https://example.com", "run"];
        let cli = Cli::parse_from(base.iter().chain(extra));
        let Some(Command::Run(run)) = cli.command else {
            panic!("expected run");
        };
        *run
    }

    #[test]
    fn operation_mode_defaults_to_account() {
        assert_eq!(run_args(&[]).operation_mode, OperationMode::Account);
        let run = run_args(&["--operation-mode", "organization"]);
        assert_eq!(run.operation_mode, OperationMode::Organization);
    }

    #[test]
    fn account_lists_require_organization_mode() {
        assert!(run_args(&[]).validate_mode().is_ok());
        for flag in ["--allow-accounts", "--deny-accounts"] {
            let args = [flag, "123456789012"];
            assert!(run_args(&args).validate_mode().is_err());
            let args = [flag, "123456789012", "--operation-mode", "organization"];
            assert!(run_args(&args).validate_mode().is_ok());
        }
    }

    #[test]
    fn leader_election_defaults_off() {
        let cli = Cli::parse_from(["ahen", "--slack-webhook-url", "https://example.com", "run"]);
        let Some(Command::Run(run)) = cli.command else {
            panic!("expected run");
        };
        assert!(!run.leader_election.enabled);
        assert!(run.leader_election.validate().is_ok());
    }
}
