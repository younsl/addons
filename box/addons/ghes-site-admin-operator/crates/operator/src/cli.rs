use std::path::PathBuf;

use clap::{Parser, ValueEnum};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum LogFormat {
    #[default]
    Json,
    Text,
}

#[derive(Parser, Debug)]
#[command(
    name = "ghes-site-admin-operator",
    version,
    about = "Manages GitHub Enterprise Server teams, organization roles, GitLab push mirrors, and actions synced from GitHub.com from Kubernetes custom resources"
)]
pub struct Cli {
    /// Log level (trace, debug, info, warn, error). `RUST_LOG` overrides it.
    #[arg(long, env = "LOG_LEVEL", default_value = "info")]
    pub log_level: String,

    #[arg(long, env = "LOG_FORMAT", value_enum, default_value_t = LogFormat::Json)]
    pub log_format: LogFormat,

    /// GitHub Enterprise Server base URL, such as `https://github.example.com`.
    #[arg(long, env = "GHES_URL")]
    pub ghes_url: String,

    /// Token of an organization owner or site administrator with the
    /// `admin:org` scope.
    #[arg(long, env = "GHES_TOKEN", hide_env_values = true)]
    pub ghes_token: String,

    /// PEM bundle of extra CA certificates that sign the GHES certificate.
    #[arg(long, env = "GHES_CA_FILE")]
    pub ghes_ca_file: Option<PathBuf>,

    /// GitLab base URL, such as `https://gitlab.example.com`. Unset leaves
    /// `PushMirror` resources `NotConfigured`.
    #[arg(long, env = "GITLAB_URL", requires_all = ["gitlab_token", "ghes_mirror_token"])]
    pub gitlab_url: Option<String>,

    /// GitLab token with the `api` scope and the Maintainer role on the
    /// mirrored groups.
    #[arg(long, env = "GITLAB_TOKEN", hide_env_values = true)]
    pub gitlab_token: Option<String>,

    /// PEM bundle of extra CA certificates that sign the GitLab certificate.
    #[arg(long, env = "GITLAB_CA_FILE")]
    pub gitlab_ca_file: Option<PathBuf>,

    /// Token GitLab pushes to GHES with, of a user the operator gives push
    /// access to each mirrored repository. Needs the `repo` and `workflow`
    /// scopes.
    #[arg(long, env = "GHES_MIRROR_TOKEN", hide_env_values = true)]
    pub ghes_mirror_token: Option<String>,

    /// Web root of the Git server `ActionsSync` copies from.
    #[arg(
        long,
        env = "ACTIONS_SYNC_SOURCE_URL",
        default_value = "https://github.com"
    )]
    pub actions_sync_source_url: String,

    /// Token for the `ActionsSync` source, to read private repositories or
    /// avoid anonymous limits. Unset reads anonymously.
    #[arg(long, env = "ACTIONS_SYNC_SOURCE_TOKEN", hide_env_values = true)]
    pub actions_sync_source_token: Option<String>,

    /// Timeout of one GitHub or GitLab API request, in seconds.
    #[arg(long, env = "REQUEST_TIMEOUT_SECONDS", default_value_t = 30, value_parser = clap::value_parser!(u64).range(1..=600))]
    pub request_timeout_seconds: u64,

    /// How often every Team and Organization is synced again to undo changes
    /// made on GitHub, in seconds. `PushMirror` sets its own interval.
    #[arg(long, env = "RESYNC_INTERVAL_SECONDS", default_value_t = 300, value_parser = clap::value_parser!(u64).range(30..))]
    pub resync_interval_seconds: u64,

    /// How often a resource with users that have no account yet (never
    /// signed in through SSO, or suspended) is synced again, in seconds.
    #[arg(long, env = "WAITING_RESYNC_INTERVAL_SECONDS", default_value_t = 60, value_parser = clap::value_parser!(u64).range(10..))]
    pub waiting_resync_interval_seconds: u64,

    /// Preflight attempts before giving up on network errors, server
    /// errors, and rate limits.
    #[arg(long, env = "PREFLIGHT_ATTEMPTS", default_value_t = 5, value_parser = clap::value_parser!(u32).range(1..=20))]
    pub preflight_attempts: u32,

    /// Port of the `/healthz`, `/readyz`, and `/metrics` server.
    #[arg(long, env = "HTTP_PORT", default_value_t = 8080)]
    pub http_port: u16,

    /// Serves the web console of sync status and manual sync.
    #[arg(long, env = "CONSOLE_ENABLED", default_value_t = true, action = clap::ArgAction::Set)]
    pub console_enabled: bool,

    /// Port of the web console, apart from the probes and metrics so it can
    /// be exposed alone.
    #[arg(long, env = "CONSOLE_PORT", default_value_t = 8081)]
    pub console_port: u16,

    /// PEM certificate chain the console serves TLS with. With the key set,
    /// the console speaks TLS 1.3 only and prefers the X25519MLKEM768
    /// post-quantum key exchange. The file is read again when it changes.
    #[arg(long, env = "CONSOLE_TLS_CERT_FILE", requires = "console_tls_key_file")]
    pub console_tls_cert_file: Option<PathBuf>,

    /// PEM private key of the console certificate.
    #[arg(long, env = "CONSOLE_TLS_KEY_FILE", requires = "console_tls_cert_file")]
    pub console_tls_key_file: Option<PathBuf>,

    /// Lets the console queue a sync of a resource ahead of its resync
    /// interval. Off leaves the console read-only.
    #[arg(long, env = "CONSOLE_MANUAL_SYNC", default_value_t = true, action = clap::ArgAction::Set)]
    pub console_manual_sync: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    const REQUIRED: [&str; 5] = [
        "ghes-site-admin-operator",
        "--ghes-url",
        "https://github.example.com",
        "--ghes-token",
        "t",
    ];

    #[test]
    fn definition_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn defaults() {
        let cli = Cli::try_parse_from(REQUIRED).unwrap();
        assert_eq!(cli.log_level, "info");
        assert_eq!(cli.log_format, LogFormat::Json);
        assert_eq!(cli.request_timeout_seconds, 30);
        assert_eq!(cli.resync_interval_seconds, 300);
        assert_eq!(cli.waiting_resync_interval_seconds, 60);
        assert_eq!(cli.http_port, 8080);
        assert!(cli.ghes_ca_file.is_none());
        assert_eq!(cli.preflight_attempts, 5);
        assert!(cli.gitlab_url.is_none());
        assert!(cli.ghes_mirror_token.is_none());
        assert_eq!(cli.actions_sync_source_url, "https://github.com");
        assert!(cli.actions_sync_source_token.is_none());
        assert!(cli.console_enabled);
        assert_eq!(cli.console_port, 8081);
        assert!(cli.console_manual_sync);
    }

    #[test]
    fn console_can_be_read_only_or_off() {
        let mut args = REQUIRED.to_vec();
        args.extend(["--console-manual-sync", "false", "--console-port", "9091"]);
        let cli = Cli::try_parse_from(args).unwrap();
        assert!(cli.console_enabled);
        assert!(!cli.console_manual_sync);
        assert_eq!(cli.console_port, 9091);
        let mut args = REQUIRED.to_vec();
        args.extend(["--console-enabled", "false"]);
        assert!(!Cli::try_parse_from(args).unwrap().console_enabled);
    }

    #[test]
    fn console_tls_needs_both_files() {
        let mut args = REQUIRED.to_vec();
        args.extend(["--console-tls-cert-file", "/etc/console-tls/tls.crt"]);
        assert!(Cli::try_parse_from(args.clone()).is_err());
        args.extend(["--console-tls-key-file", "/etc/console-tls/tls.key"]);
        let cli = Cli::try_parse_from(args).unwrap();
        assert_eq!(
            cli.console_tls_key_file,
            Some(PathBuf::from("/etc/console-tls/tls.key"))
        );
    }

    #[test]
    fn gitlab_needs_both_tokens() {
        let mut args = REQUIRED.to_vec();
        args.extend([
            "--gitlab-url",
            "https://gitlab.example.com",
            "--gitlab-token",
            "g",
        ]);
        assert!(Cli::try_parse_from(args.clone()).is_err());
        args.extend([
            "--ghes-mirror-token",
            "m",
            "--gitlab-ca-file",
            "/etc/gitlab-ca/ca.crt",
        ]);
        let cli = Cli::try_parse_from(args).unwrap();
        assert_eq!(
            cli.gitlab_url.as_deref(),
            Some("https://gitlab.example.com")
        );
        assert_eq!(
            cli.gitlab_ca_file,
            Some(PathBuf::from("/etc/gitlab-ca/ca.crt"))
        );
    }

    #[test]
    fn rejects_a_too_short_resync() {
        let mut args = REQUIRED.to_vec();
        args.extend(["--resync-interval-seconds", "5"]);
        assert!(Cli::try_parse_from(args).is_err());
    }

    #[test]
    fn requires_url_and_token() {
        assert!(Cli::try_parse_from(["ghes-site-admin-operator"]).is_err());
    }

    #[test]
    fn parses_overrides() {
        let mut args = REQUIRED.to_vec();
        args.extend([
            "--log-format",
            "text",
            "--ghes-ca-file",
            "/etc/ghes/ca.crt",
            "--http-port",
            "9090",
            "--actions-sync-source-url",
            "https://github.example.org",
        ]);
        let cli = Cli::try_parse_from(args).unwrap();
        assert_eq!(cli.log_format, LogFormat::Text);
        assert_eq!(cli.ghes_ca_file, Some(PathBuf::from("/etc/ghes/ca.crt")));
        assert_eq!(cli.http_port, 9090);
        assert_eq!(cli.actions_sync_source_url, "https://github.example.org");
    }
}
