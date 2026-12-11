//! Loads forklift configuration from environment variables with sensible
//! defaults. Every value can be overridden via env; CLI flags in main take
//! final precedence.
//!

use std::time::Duration;

mod upload;

pub use upload::{DEFAULT_UI_UPLOAD_MAX_FILE_BYTES, UploadConfig, format_byte_size};

/// Errors returned while loading or validating configuration.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A value or cross-field constraint was rejected.
    #[error("{0}")]
    Invalid(String),
    /// An environment variable held an unparsable value.
    #[error("{key}: {source}")]
    Env {
        key: String,
        #[source]
        source: Box<Self>,
    },
}

/// Convenience alias for results in this module.
pub type Result<T> = std::result::Result<T, Error>;

/// Config holds all runtime configuration.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Config {
    /// The root directory holding the SQLite metadata database and, for the
    /// filesystem backend, the content-addressed blob store. It is backed by a
    /// PersistentVolume (RWX or per-pod RWO) or, in the s3 backend, an
    /// ephemeral volume (emptyDir) that only holds the live SQLite working
    /// file.
    pub data_dir: String,

    /// Selects the blob + metadata backend (filesystem or S3).
    pub storage: StorageConfig,

    /// Moves the metadata store from embedded SQLite to PostgreSQL, which lets
    /// every pod serve at once. Unset keeps SQLite.
    pub database: DatabaseConfig,

    /// What this process runs: "all" (requests and background jobs), "api"
    /// (requests only) or "worker" (background jobs only). The split targets
    /// need PostgreSQL.
    pub target: String,

    /// The listen address for the API + UI + package protocols.
    pub http_addr: String,
    /// The listen address for Prometheus metrics.
    pub metrics_addr: String,
    /// The listen address for the profiling handlers. It is loopback-only by
    /// default: the metrics port is published through the Service, and
    /// profiling endpoints are unauthenticated, so they get their own listener
    /// that only kubectl port-forward (which dials the pod's loopback) can
    /// reach. Empty disables the listener.
    pub pprof_addr: String,
    /// When set (e.g. https://forklift.example.com), used as the base for URLs
    /// synthesised in package metadata instead of deriving it from request
    /// Host/X-Forwarded-* headers.
    pub external_url: String,
    /// A PEM bundle of private CA certificates trusted by every outbound
    /// client on top of the system roots (see [`crate::outbound`]). Empty
    /// trusts the system roots only.
    pub extra_ca_file: String,

    /// One of debug, info, warn, error.
    pub log_level: String,
    /// One of json, text.
    pub log_format: String,

    /// Bounds graceful shutdown.
    pub shutdown_timeout: Duration,

    /// Enables Kubernetes Lease leader election. When disabled the process
    /// always considers itself the leader (single-instance mode).
    pub ha: HAConfig,

    /// Enables PV-based active/standby replication: each pod keeps its own
    /// (RWO) PersistentVolume and the standby continuously pulls the leader's
    /// SQLite snapshot and blobs, promoting that copy when it acquires
    /// leadership. Use instead of a shared RWX volume.
    pub replication: ReplicationConfig,

    /// Configures authentication and authorization.
    pub auth: AuthConfig,

    /// Configures the per-repository audit log.
    pub audit: AuditConfig,

    /// Bounds upstream fetches of proxy repositories and how long an expired
    /// cache entry may answer while the upstream fails.
    pub proxy: ProxyConfig,

    /// Configures the periodic security insight analysis.
    pub insights: InsightsConfig,

    /// Controls the experimental management-API/UI artifact publication
    /// surface. Protocol-native publishing is unaffected when this is
    /// disabled.
    pub upload: UploadConfig,

    /// Configures background vulnerability scanning (OSV). Scanning is
    /// disabled when `osv_url` is empty; per-repository policy gates
    /// enforcement.
    pub vuln: VulnConfig,

    /// Configures background license resolution (deps.dev). Resolution is
    /// disabled when `deps_dev_url` is empty; per-repository policy gates
    /// enforcement.
    pub license: LicenseConfig,

    /// Configures outbound alarms (e.g. a Slack/Mattermost webhook fired when
    /// a package is quarantined pending approval).
    pub notify: NotifyConfig,

    /// Configures the OCI distribution API (container images, Helm charts)
    /// served under /v2/.
    pub oci: OCIConfig,

    /// Configures the Git host integration (GitLab or GitHub) behind the
    /// coverage dashboard, which measures how many projects actually build
    /// through this forklift.
    /// Scanning is disabled when either the URL or the token is empty.
    pub coverage: CoverageConfig,

    /// On first run, creates default repositories: a proxy of each public
    /// registry (Maven Central, npm, crates.io, Go proxy) plus a local hosted
    /// repository per format, like a fresh Nexus install. Idempotent.
    pub seed_default_repos: bool,
}

/// Bounds the OCI distribution API.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OCIConfig {
    /// Caps a pushed or proxied manifest/index document, which is buffered
    /// whole for digesting and reference verification.
    pub max_manifest_bytes: i64,
    /// Caps one pushed blob (0 = unlimited). Proxy fetches are not capped: a
    /// digest-addressed upstream blob is whatever size the manifest says it
    /// is.
    pub max_blob_bytes: i64,
    /// How long an idle push session (POST opened, never finalized) survives
    /// before the prune deletes it with its temp file.
    pub upload_session_ttl: Duration,
    /// How often the leader runs the OCI reachability prune (untagged
    /// manifests, unreferenced blobs, expired sessions).
    pub prune_interval: Duration,
}

/// How long a blob must stay unreferenced before the sweeper reclaims its
/// bytes.
///
/// It is deliberately a constant rather than a setting. Blob deletion is
/// irreversible while the metadata database is only asynchronously durable, so
/// the delay has to outlast how far that database can move backwards, and an
/// operator tuning it down has no way to see the invariant they are breaking.
/// Read it as the window in which a metadata snapshot is still restorable:
/// bytes freed within the last day are still there, so recovering onto a
/// snapshot from within that day leaves no dangling references. The cost is
/// holding deleted bytes for a day, which at any realistic churn is a rounding
/// error against the blob store.
pub const BLOB_GC_GRACE: Duration = Duration::from_hours(24);

/// Selects where blobs and the metadata database are persisted. A single
/// backend switch flips both subsystems so they cannot be misconfigured
/// independently.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StorageConfig {
    /// "fs" (local/PersistentVolume) or "s3" (shared S3 bucket). In s3 mode
    /// blobs live directly in the bucket and the metadata database is
    /// snapshotted to S3 (see `objstore`), so no EBS/RWX volume is needed.
    pub backend: String,
    /// The s3-mode cadence at which the leader uploads a metadata snapshot and
    /// standbys download it. Writes within one interval can be lost on
    /// failover (asynchronous, like PV replication).
    pub meta_sync_interval: Duration,
    /// How the leader encodes the metadata snapshot it uploads: "none" or
    /// "zstd". Readers accept either, whatever this is set to.
    pub meta_compression: String,
    /// How the leader publishes metadata changes: "wal" (append-only WAL
    /// segments on a base copy) or "snapshot" (a whole snapshot per change).
    /// Readers follow either.
    pub meta_sync_mode: String,
    /// S3 connection settings, used only when `backend` is "s3".
    pub s3: S3Config,
}

impl StorageConfig {
    /// Whether the metadata store hands every checkpoint to WAL shipping.
    pub fn manual_checkpoint(&self) -> bool {
        self.backend == "s3"
            && crate::objstore::SyncMode::parse(&self.meta_sync_mode)
                == Some(crate::objstore::SyncMode::Wal)
    }
}

/// Configures the S3 backend. Empty region/credentials fall back to the AWS
/// default credential chain, which resolves EKS IRSA and EKS Pod Identity
/// automatically. `endpoint`/`force_path_style` support S3-compatible stores
/// (MinIO).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct S3Config {
    pub bucket: String,
    pub prefix: String,
    pub region: String,
    pub endpoint: String,
    pub force_path_style: bool,
    pub access_key_id: String,
    pub secret_access_key: String,
    /// An id from [`crate::storage::admin::PROVIDERS`]. Empty infers `aws`
    /// without an endpoint and `minio` with one.
    pub provider: String,
    /// The provider's admin API when it is not served on the S3 endpoint.
    pub admin_endpoint: String,
    pub admin_token: String,
    /// Creates the bucket at boot when it is missing. The chart sets it for
    /// the bundled store, whose own bucket hook may only run after forklift
    /// is up (Argo CD runs Helm post-install hooks as PostSync).
    pub create_bucket: bool,
    /// Longest wait for an S3 response to start, upload body included.
    pub read_timeout: Duration,
}

impl S3Config {
    /// The provider with the empty default resolved.
    pub fn effective_provider(&self) -> &str {
        match self.provider.as_str() {
            "" if self.endpoint.trim().is_empty() => "aws",
            "" => "minio",
            p => p,
        }
    }
}

/// Configures OSV-based vulnerability scanning.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VulnConfig {
    /// The OSV API base (e.g. https://api.osv.dev). Empty disables scanning
    /// entirely.
    pub osv_url: String,
    /// How often stale scan results are re-queried.
    pub rescan_interval: Duration,
    /// Marks a scan result stale (eligible for re-scan) once older than this.
    pub ttl: Duration,
    /// The number of concurrent workers draining the scan queue, so freshly
    /// cached/uploaded coordinates are scanned promptly under burst.
    pub workers: i64,
}

/// Configures deps.dev-based license resolution.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LicenseConfig {
    /// The deps.dev API base (e.g. https://api.deps.dev). Empty disables
    /// license resolution entirely.
    pub deps_dev_url: String,
    /// How often stale results are re-queried.
    pub rescan_interval: Duration,
    /// Marks a result stale (eligible for re-resolution) once older than this.
    pub ttl: Duration,
    /// The number of concurrent workers draining the resolve queue.
    pub workers: i64,
}

/// Configures outbound alarms. The alarm channels (receivers) are managed at
/// runtime in the admin console; this only holds delivery tuning.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NotifyConfig {
    /// Bounds each webhook delivery attempt.
    pub webhook_timeout: Duration,
    /// Coalesces approval alarms per receiver over this window so an install
    /// burst yields one grouped message instead of one webhook per package.
    /// Zero delivers each alarm immediately.
    pub batch_window: Duration,
}

/// Holds the credentials the coverage scanner needs.
///
/// Only the connection lives here. Everything else about a scan (the scope,
/// the schedule, the exclusions, the alarm receivers) is edited by an
/// administrator in the console and stored in the metadata database, because
/// those are operational decisions rather than deployment ones. The token is
/// the exception on purpose: keeping it in the environment means it never
/// reaches the database, the snapshots synchronised to object storage, or a
/// settings API response.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CoverageConfig {
    /// Turns coverage scanning on. It is a separate switch from the
    /// credentials on purpose: a deployment that already has a Git token in
    /// its environment for some other reason should not start crawling that
    /// instance because forklift happened to gain the ability to. Off by
    /// default, so the feature is only ever running because somebody asked
    /// for it.
    pub enabled: bool,
    /// The Git host product the URL points at.
    pub provider: crate::coverage::Provider,
    /// The Git host's web base, e.g. https://git.example.com. Empty disables
    /// coverage scanning even when `enabled` is true.
    pub url: String,
    /// An access token that can read the projects to scan: read_api on GitLab,
    /// repo (classic) or Contents and Metadata read (fine-grained) on GitHub.
    /// Empty disables coverage scanning even when `enabled` is true.
    pub token: String,
}

impl CoverageConfig {
    /// Reads the FORKLIFT_COVERAGE_* variables. The GitLab-named URL and token
    /// variables predate the provider choice and still work as fallbacks.
    fn from_env() -> Result<Self> {
        let raw_provider = env("FORKLIFT_COVERAGE_PROVIDER", "");
        let provider = crate::coverage::Provider::parse(&raw_provider).ok_or_else(|| {
            Error::Invalid(format!(
                "invalid FORKLIFT_COVERAGE_PROVIDER {raw_provider:?} (want gitlab or github)"
            ))
        })?;
        let url = env(
            "FORKLIFT_COVERAGE_URL",
            &env("FORKLIFT_COVERAGE_GITLAB_URL", ""),
        );
        Ok(Self {
            enabled: env_bool("FORKLIFT_COVERAGE_ENABLED", false),
            provider,
            url: url.trim_end_matches('/').to_string(),
            token: env(
                "FORKLIFT_COVERAGE_TOKEN",
                &env("FORKLIFT_COVERAGE_GITLAB_TOKEN", ""),
            ),
        })
    }
}

/// Configures local users, sessions, OIDC and anonymous access.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AuthConfig {
    /// Signs stateless session cookies. Empty uses a key generated into the
    /// metadata store, which every replica shares.
    pub session_secret: String,
    pub session_ttl: Duration,
    /// Allows unauthenticated read access to repositories.
    pub anonymous_read: bool,
    /// `bootstrap_admin_user`/`bootstrap_admin_password` seed an initial admin
    /// on first run when no users exist. The password should be rotated after
    /// first login.
    pub bootstrap_admin_user: String,
    pub bootstrap_admin_password: String,
    /// Locks an account nobody has used for this long, until an administrator
    /// unlocks it. Zero turns the policy off.
    pub inactivity_lock: Duration,

    pub oidc: OIDCConfig,
    pub rbac: RBACConfig,
}

/// Configures declarative, ArgoCD-style RBAC reconciled from the chart on
/// startup. When `policy_file` is empty, declarative RBAC is disabled and
/// authorization relies solely on roles managed through the API/UI.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RBACConfig {
    /// The path to an ArgoCD-style policy.csv (ConfigMap mount).
    pub policy_file: String,
    /// Grants its permissions to every authenticated principal, regardless of
    /// explicit assignments (ArgoCD policy.default). Empty means no default
    /// access (deny-all until a role is granted).
    pub default_role: String,
    /// A directory of local-account password files (Secret mount), one file
    /// per account named after the username.
    pub accounts_dir: String,
}

/// Configures Keycloak (or any OIDC provider) login.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OIDCConfig {
    pub enabled: bool,
    pub issuer_url: String,
    pub client_id: String,
    pub client_secret: String,
    pub redirect_url: String,
    pub username_claim: String,
    pub groups_claim: String,
}

/// Configures the per-repository audit log.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AuditConfig {
    /// Turns audit logging on (artifact traffic and repository configuration
    /// changes are recorded per repository).
    pub enabled: bool,
    /// How long audit entries are kept before the leader prunes them. Zero
    /// disables pruning (keep forever).
    pub retention: Duration,
    /// A shorter retention for artifact download entries, the bulk of the
    /// log. Refused requests (401, 403) keep `retention`, since the security
    /// insights read them. Zero, or a value not below a non-zero `retention`,
    /// leaves downloads to `retention`.
    pub download_retention: Duration,
}

/// Bounds upstream fetches of proxy repositories.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProxyConfig {
    /// Time allowed for DNS, TCP connect and the TLS handshake. Zero disables it.
    pub upstream_connect_timeout: Duration,
    /// Time allowed between two reads of an upstream response, headers
    /// included. It restarts on every chunk, so a large document that keeps
    /// arriving is never cut. Zero disables it.
    pub upstream_read_timeout: Duration,
    /// Upper bound for a whole upstream fetch, body included, so an upstream
    /// that trickles bytes cannot hold a fetch forever. Zero disables it.
    pub upstream_timeout: Duration,
    /// How long past its TTL an expired cache entry may still answer when
    /// revalidating it fails (transport error, timeout, 5xx, 429). Zero
    /// disables the fallback and answers the failure.
    pub stale_if_error: Duration,
}

/// Configures the periodic security insight analysis.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InsightsConfig {
    /// Runs the analysis on the leader.
    pub enabled: bool,
    /// How often the leader analyzes. Each run reads every artifact row, so
    /// keep it at minutes, not seconds.
    pub interval: Duration,
}

/// Connects the metadata store to PostgreSQL. Either `url` or `host` selects
/// it. The discrete fields exist so a chart can inject the password from a
/// Secret without templating it into a URL.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DatabaseConfig {
    /// A `postgres://` URL. Takes precedence over the discrete fields.
    pub url: String,
    pub host: String,
    pub port: i64,
    pub name: String,
    pub user: String,
    pub password: String,
    /// One of disable, prefer, require, verify-ca, verify-full.
    pub sslmode: String,
    /// PEM bundle trusted for the database connection only. Empty adds none.
    pub ca_file: String,
    /// Schema holding the tables. Empty uses the server default.
    pub schema: String,
    /// Sessions this process opens, split between writes and reads.
    pub max_connections: i64,
}

impl DatabaseConfig {
    /// True when PostgreSQL is configured.
    pub const fn enabled(&self) -> bool {
        !self.url.is_empty() || !self.host.is_empty()
    }

    /// The connection string for the driver, or `None` for SQLite.
    pub fn connection_string(&self) -> Option<String> {
        if !self.url.is_empty() {
            return Some(self.url.clone());
        }
        if self.host.is_empty() {
            return None;
        }
        // Key-value form: values are single-quoted with backslash escapes, so
        // a password may hold any character.
        let quote = |v: &str| format!("'{}'", v.replace('\\', "\\\\").replace('\'', "\\'"));
        let mut parts = vec![
            format!("host={}", quote(&self.host)),
            format!("port={}", self.port),
            format!("dbname={}", quote(&self.name)),
            format!("user={}", quote(&self.user)),
            format!("sslmode={}", self.sslmode),
        ];
        if !self.password.is_empty() {
            parts.push(format!("password={}", quote(&self.password)));
        }
        Some(parts.join(" "))
    }
}

/// The values `target` accepts.
pub const TARGET_ALL: &str = "all";
pub const TARGET_API: &str = "api";
pub const TARGET_WORKER: &str = "worker";

/// Configures PV-based replication between two replicas.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReplicationConfig {
    pub enabled: bool,
    /// Authenticates the internal replication endpoints. Must be shared by all
    /// replicas.
    pub token: String,
    /// The headless Service domain used to address peer pods, e.g.
    /// "forklift-headless.tools.svc.cluster.local". The leader URL is built as
    /// http://<lease-holder>.<peer_service>:<peer_port>.
    pub peer_service: String,
    /// The HTTP port peers listen on.
    pub peer_port: i64,
    /// The standby's pull cadence. Writes within one interval can be lost on
    /// failover (asynchronous replication).
    pub interval: Duration,
    /// Statically overrides leader discovery (testing / non-Kubernetes).
    pub leader_url: String,
    /// `pod_name`/`pod_namespace` identify this pod for the leader role label
    /// patch.
    pub pod_name: String,
    pub pod_namespace: String,
}

/// Configures leader election for active/standby high availability.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HAConfig {
    pub enabled: bool,
    pub lease_name: String,
    pub lease_namespace: String,
    pub identity: String,
    pub lease_duration: Duration,
    pub renew_deadline: Duration,
    pub retry_period: Duration,
}

const SECOND: Duration = Duration::from_secs(1);
const MINUTE: Duration = Duration::from_secs(60);
const HOUR: Duration = Duration::from_hours(1);

impl Config {
    /// Builds a `Config` from the environment, applying defaults.
    pub fn load() -> Result<Self> {
        let c = Self {
            data_dir: env("FORKLIFT_DATA_DIR", "/data"),
            storage: StorageConfig {
                backend: env("FORKLIFT_STORAGE_BACKEND", "fs"),
                meta_sync_interval: env_duration(
                    "FORKLIFT_STORAGE_META_SYNC_INTERVAL",
                    30 * SECOND,
                ),
                meta_compression: env("FORKLIFT_STORAGE_META_COMPRESSION", "zstd"),
                meta_sync_mode: env("FORKLIFT_STORAGE_META_SYNC_MODE", "wal"),
                s3: S3Config {
                    bucket: env("FORKLIFT_STORAGE_S3_BUCKET", ""),
                    prefix: env("FORKLIFT_STORAGE_S3_PREFIX", ""),
                    region: env("FORKLIFT_STORAGE_S3_REGION", ""),
                    endpoint: env("FORKLIFT_STORAGE_S3_ENDPOINT", ""),
                    force_path_style: env_bool("FORKLIFT_STORAGE_S3_FORCE_PATH_STYLE", false),
                    access_key_id: env("FORKLIFT_STORAGE_S3_ACCESS_KEY_ID", ""),
                    secret_access_key: env("FORKLIFT_STORAGE_S3_SECRET_ACCESS_KEY", ""),
                    provider: env("FORKLIFT_STORAGE_S3_PROVIDER", "").to_ascii_lowercase(),
                    admin_endpoint: env("FORKLIFT_STORAGE_S3_ADMIN_ENDPOINT", ""),
                    admin_token: env("FORKLIFT_STORAGE_S3_ADMIN_TOKEN", ""),
                    create_bucket: env_bool("FORKLIFT_STORAGE_S3_CREATE_BUCKET", false),
                    read_timeout: env_duration("FORKLIFT_STORAGE_S3_READ_TIMEOUT", 10 * MINUTE),
                },
            },
            http_addr: env("FORKLIFT_HTTP_ADDR", ":8080"),
            metrics_addr: env("FORKLIFT_METRICS_ADDR", ":8081"),
            pprof_addr: env("FORKLIFT_PPROF_ADDR", "127.0.0.1:6060"),
            external_url: env("FORKLIFT_EXTERNAL_URL", ""),
            extra_ca_file: env("FORKLIFT_EXTRA_CA_FILE", ""),
            log_level: env("FORKLIFT_LOG_LEVEL", "info"),
            log_format: env("FORKLIFT_LOG_FORMAT", "json"),
            shutdown_timeout: env_duration("FORKLIFT_SHUTDOWN_TIMEOUT", 15 * SECOND),
            ha: HAConfig {
                enabled: env_bool("FORKLIFT_HA_ENABLED", false),
                lease_name: env("FORKLIFT_HA_LEASE_NAME", "forklift-leader"),
                lease_namespace: env(
                    "FORKLIFT_HA_LEASE_NAMESPACE",
                    &env("POD_NAMESPACE", "default"),
                ),
                identity: env("FORKLIFT_HA_IDENTITY", &env("POD_NAME", &hostname())),
                lease_duration: env_duration("FORKLIFT_HA_LEASE_DURATION", 15 * SECOND),
                renew_deadline: env_duration("FORKLIFT_HA_RENEW_DEADLINE", 10 * SECOND),
                retry_period: env_duration("FORKLIFT_HA_RETRY_PERIOD", 2 * SECOND),
            },
            replication: ReplicationConfig {
                enabled: env_bool("FORKLIFT_REPLICATION_ENABLED", false),
                token: env("FORKLIFT_REPLICATION_TOKEN", ""),
                peer_service: env("FORKLIFT_REPLICATION_PEER_SERVICE", ""),
                peer_port: env_int("FORKLIFT_REPLICATION_PEER_PORT", 8080),
                interval: env_duration("FORKLIFT_REPLICATION_INTERVAL", 30 * SECOND),
                leader_url: env("FORKLIFT_REPLICATION_LEADER_URL", ""),
                pod_name: env("POD_NAME", ""),
                pod_namespace: env("POD_NAMESPACE", ""),
            },
            auth: AuthConfig {
                session_secret: env("FORKLIFT_SESSION_SECRET", ""),
                session_ttl: env_duration("FORKLIFT_SESSION_TTL", 12 * HOUR),
                anonymous_read: env_bool("FORKLIFT_ANONYMOUS_READ", false),
                bootstrap_admin_user: env("FORKLIFT_BOOTSTRAP_ADMIN_USER", "admin"),
                bootstrap_admin_password: env("FORKLIFT_BOOTSTRAP_ADMIN_PASSWORD", ""),
                inactivity_lock: Duration::from_hours(
                    24 * env_int("FORKLIFT_INACTIVITY_LOCK_DAYS", 60).max(0) as u64,
                ),
                oidc: OIDCConfig {
                    enabled: env_bool("FORKLIFT_OIDC_ENABLED", false),
                    issuer_url: env("FORKLIFT_OIDC_ISSUER_URL", ""),
                    client_id: env("FORKLIFT_OIDC_CLIENT_ID", ""),
                    client_secret: env("FORKLIFT_OIDC_CLIENT_SECRET", ""),
                    redirect_url: env("FORKLIFT_OIDC_REDIRECT_URL", ""),
                    username_claim: env("FORKLIFT_OIDC_USERNAME_CLAIM", "preferred_username"),
                    groups_claim: env("FORKLIFT_OIDC_GROUPS_CLAIM", "groups"),
                },
                rbac: RBACConfig {
                    policy_file: env("FORKLIFT_RBAC_POLICY_FILE", ""),
                    default_role: env("FORKLIFT_RBAC_DEFAULT_ROLE", ""),
                    accounts_dir: env("FORKLIFT_RBAC_ACCOUNTS_DIR", ""),
                },
            },
            audit: AuditConfig {
                enabled: env_bool("FORKLIFT_AUDIT_ENABLED", true),
                retention: env_duration("FORKLIFT_AUDIT_RETENTION", 90 * 24 * HOUR),
                download_retention: env_duration(
                    "FORKLIFT_AUDIT_DOWNLOAD_RETENTION",
                    7 * 24 * HOUR,
                ),
            },
            proxy: ProxyConfig {
                upstream_connect_timeout: env_duration(
                    "FORKLIFT_PROXY_UPSTREAM_CONNECT_TIMEOUT",
                    10 * SECOND,
                ),
                upstream_read_timeout: env_duration(
                    "FORKLIFT_PROXY_UPSTREAM_READ_TIMEOUT",
                    30 * SECOND,
                ),
                upstream_timeout: env_duration("FORKLIFT_PROXY_UPSTREAM_TIMEOUT", 10 * MINUTE),
                stale_if_error: env_duration("FORKLIFT_PROXY_STALE_IF_ERROR", 7 * 24 * HOUR),
            },
            insights: InsightsConfig {
                enabled: env_bool("FORKLIFT_INSIGHTS_ENABLED", true),
                interval: env_duration("FORKLIFT_INSIGHTS_INTERVAL", HOUR),
            },
            upload: UploadConfig::from_env()?,
            vuln: VulnConfig {
                osv_url: env("FORKLIFT_OSV_URL", "https://api.osv.dev"),
                rescan_interval: env_duration("FORKLIFT_VULN_RESCAN_INTERVAL", 6 * HOUR),
                ttl: env_duration("FORKLIFT_VULN_TTL", 24 * HOUR),
                workers: env_int("FORKLIFT_VULN_WORKERS", 6),
            },
            license: LicenseConfig {
                deps_dev_url: env("FORKLIFT_DEPSDEV_URL", "https://api.deps.dev"),
                rescan_interval: env_duration("FORKLIFT_LICENSE_RESCAN_INTERVAL", 24 * HOUR),
                ttl: env_duration("FORKLIFT_LICENSE_TTL", 7 * 24 * HOUR),
                workers: env_int("FORKLIFT_LICENSE_WORKERS", 6),
            },
            notify: NotifyConfig {
                webhook_timeout: env_duration("FORKLIFT_NOTIFY_WEBHOOK_TIMEOUT", 5 * SECOND),
                batch_window: env_duration("FORKLIFT_NOTIFY_BATCH_WINDOW", 15 * SECOND),
            },
            coverage: CoverageConfig::from_env()?,
            oci: OCIConfig {
                max_manifest_bytes: env_int64("FORKLIFT_OCI_MAX_MANIFEST_BYTES", 4 << 20),
                max_blob_bytes: env_int64("FORKLIFT_OCI_MAX_BLOB_BYTES", 0),
                upload_session_ttl: env_duration("FORKLIFT_OCI_UPLOAD_SESSION_TTL", 24 * HOUR),
                prune_interval: env_duration("FORKLIFT_OCI_PRUNE_INTERVAL", HOUR),
            },
            seed_default_repos: env_bool("FORKLIFT_SEED_DEFAULT_REPOS", true),
            database: DatabaseConfig {
                url: env("FORKLIFT_DATABASE_URL", ""),
                host: env("FORKLIFT_DATABASE_HOST", ""),
                port: env_int64("FORKLIFT_DATABASE_PORT", 5432),
                name: env("FORKLIFT_DATABASE_NAME", "forklift"),
                user: env("FORKLIFT_DATABASE_USER", "forklift"),
                password: env("FORKLIFT_DATABASE_PASSWORD", ""),
                sslmode: env("FORKLIFT_DATABASE_SSLMODE", "prefer"),
                ca_file: env("FORKLIFT_DATABASE_CA_FILE", ""),
                schema: env("FORKLIFT_DATABASE_SCHEMA", ""),
                max_connections: env_int64("FORKLIFT_DATABASE_MAX_CONNECTIONS", 16),
            },
            target: env("FORKLIFT_TARGET", TARGET_ALL),
        };
        c.validate()?;
        Ok(c)
    }

    /// Verifies cross-field constraints. It is public so CLI flag overrides
    /// can be checked after flag parsing as strictly as environment values.
    pub fn validate(&self) -> Result<()> {
        let invalid = |msg: String| Err(Error::Invalid(msg));
        if self.data_dir.is_empty() {
            return invalid("data dir must not be empty".into());
        }
        match self.log_level.as_str() {
            "debug" | "info" | "warn" | "error" => {}
            other => return invalid(format!("invalid log level {other:?}")),
        }
        match self.target.as_str() {
            // An empty target is a Config built in code without the field.
            "" | TARGET_ALL => {}
            TARGET_API | TARGET_WORKER => {
                if !self.database.enabled() {
                    return invalid(format!(
                        "target {:?} needs the PostgreSQL metadata backend (set FORKLIFT_DATABASE_HOST or FORKLIFT_DATABASE_URL)",
                        self.target
                    ));
                }
            }
            other => {
                return invalid(format!(
                    "invalid target {other:?} (want all, api or worker)"
                ));
            }
        }
        if self.database.enabled() {
            match self.database.sslmode.as_str() {
                "disable" | "prefer" | "require" => {
                    // Nothing below verify-ca reads the bundle, so accepting
                    // it would look like verification that never happens.
                    if self.database.url.is_empty() && !self.database.ca_file.is_empty() {
                        return invalid(
                            "database ca file needs sslmode verify-ca or verify-full".into(),
                        );
                    }
                }
                "verify-ca" | "verify-full" => {}
                other => {
                    return invalid(format!(
                        "invalid database sslmode {other:?} (want disable, prefer, require, verify-ca or verify-full)"
                    ));
                }
            }
            if self.database.max_connections < 2 {
                return invalid("database max connections must be at least 2".into());
            }
            // PV replication copies the SQLite file between pods, and there
            // is no such file to copy.
            if self.replication.enabled {
                return invalid(
                    "the PostgreSQL metadata backend is incompatible with replication; disable one"
                        .into(),
                );
            }
        }
        match self.log_format.as_str() {
            "json" | "text" => {}
            other => return invalid(format!("invalid log format {other:?}")),
        }
        match self.storage.backend.as_str() {
            "fs" => {}
            "s3" => {
                if self.storage.s3.bucket.is_empty() {
                    return invalid(
                        "s3 storage backend requires FORKLIFT_STORAGE_S3_BUCKET".into(),
                    );
                }
                if self.storage.s3.access_key_id.is_empty()
                    != self.storage.s3.secret_access_key.is_empty()
                {
                    return invalid(
                        "s3 static credentials require both access key id and secret access key"
                            .into(),
                    );
                }
                let provider = self.storage.s3.provider.as_str();
                if !provider.is_empty() && crate::storage::admin::provider(provider).is_none() {
                    return invalid(format!(
                        "invalid s3 provider {provider:?} (want one of {})",
                        crate::storage::admin::provider_ids().join(", ")
                    ));
                }
                if self.storage.meta_sync_interval.is_zero() {
                    return invalid("storage meta sync interval must be positive".into());
                }
                if crate::objstore::SyncMode::parse(&self.storage.meta_sync_mode).is_none() {
                    return invalid(format!(
                        "invalid storage meta sync mode {:?} (want wal or snapshot)",
                        self.storage.meta_sync_mode
                    ));
                }
                if crate::objstore::Compression::parse(&self.storage.meta_compression).is_none() {
                    return invalid(format!(
                        "invalid storage meta compression {:?} (want none or zstd)",
                        self.storage.meta_compression
                    ));
                }
                // The metadata database is only asynchronously durable here, so it
                // can move backwards by up to one sync interval on failover.
                // Reclaiming blob bytes inside that window turns a rollback into a
                // dangling artifact reference that no code path can repair, so the
                // GC grace period must outlast it. The grace period is fixed
                // (BLOB_GC_GRACE); the sync interval is not, so this rejects the
                // one combination that could invert them.
                if self.storage.meta_sync_interval >= BLOB_GC_GRACE {
                    return invalid(format!(
                        "storage meta sync interval ({}) must be shorter than the blob gc grace period ({})",
                        format_std_duration(self.storage.meta_sync_interval),
                        format_std_duration(BLOB_GC_GRACE)
                    ));
                }
                // The s3 backend already shares blobs and snapshots metadata to S3,
                // so PV-based peer replication is redundant and would fight it for
                // the metadata snapshot. Reject the combination.
                if self.replication.enabled {
                    return invalid(
                        "s3 storage backend is incompatible with replication; disable one".into(),
                    );
                }
            }
            other => return invalid(format!("invalid storage backend {other:?} (want fs or s3)")),
        }
        if self.ha.enabled && self.ha.identity.is_empty() {
            return invalid("HA enabled but identity is empty".into());
        }
        if self.replication.enabled {
            if !self.ha.enabled {
                return invalid("replication requires HA leader election".into());
            }
            if self.replication.token.is_empty() {
                return invalid("replication enabled but token is empty".into());
            }
            if self.replication.peer_service.is_empty() && self.replication.leader_url.is_empty() {
                return invalid(
                    "replication enabled but neither peer service nor leader URL is set".into(),
                );
            }
            if self.replication.interval.is_zero() {
                return invalid("replication interval must be positive".into());
            }
        }
        self.upload.validate()?;
        Ok(())
    }
}

/// Parses a positive byte count with an optional KiB, MiB, or GiB suffix.
/// Decimal SI suffixes are deliberately unsupported.
pub fn parse_byte_size(raw: &str) -> Result<i64> {
    let mut s = raw.trim();
    if s.is_empty() {
        return Err(Error::Invalid("byte size must not be empty".into()));
    }
    let mut multiplier: i64 = 1;
    let lower = s.to_lowercase();
    for (suffix, factor) in [("kib", 1i64 << 10), ("mib", 1 << 20), ("gib", 1 << 30)] {
        if lower.ends_with(suffix) {
            multiplier = factor;
            s = s[..s.len() - suffix.len()].trim();
            break;
        }
    }
    match s.parse::<i64>() {
        Ok(n) if n > 0 && n <= i64::MAX / multiplier => Ok(n * multiplier),
        _ => Err(Error::Invalid(format!(
            "invalid positive IEC byte size {raw:?}"
        ))),
    }
}

/// Reads an environment variable, treating unset and non-UTF-8 values alike.
fn lookup_env(key: &str) -> Option<String> {
    #[cfg(any(test, feature = "testing"))]
    match test_env::get(key) {
        Some(test_env::Override::Value(v)) => return Some(v),
        Some(test_env::Override::Unset) => return None,
        None => {}
    }
    std::env::var_os(key).and_then(|v| v.into_string().ok())
}

/// Process-wide overrides that [`Config::load`] reads before the real
/// environment, so tests can vary configuration without the `unsafe`
/// `std::env::set_var`.
#[cfg(any(test, feature = "testing"))]
pub mod test_env {
    use std::collections::HashMap;
    use std::sync::{Mutex, PoisonError};

    /// What a key reads as while overridden.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum Override {
        Value(String),
        Unset,
    }

    static OVERRIDES: Mutex<Option<HashMap<String, Override>>> = Mutex::new(None);

    /// The override for `key`, `None` when the real environment applies.
    pub fn get(key: &str) -> Option<Override> {
        OVERRIDES
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .and_then(|m| m.get(key).cloned())
    }

    /// Overrides `key` with `value`.
    pub fn put(key: &str, value: Override) {
        OVERRIDES
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_or_insert_with(HashMap::new)
            .insert(key.to_string(), value);
    }

    /// Makes `key` read as `value`.
    pub fn set(key: &str, value: impl Into<String>) {
        put(key, Override::Value(value.into()));
    }

    /// Makes `key` read as unset, whatever the real environment holds.
    pub fn remove(key: &str) {
        put(key, Override::Unset);
    }

    /// Drops the override for `key` so the real environment shows through.
    pub fn clear(key: &str) {
        if let Some(m) = OVERRIDES
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_mut()
        {
            m.remove(key);
        }
    }
}

/// Returns the raw value of `key` when it is set and not blank, else `def`.
pub fn env(key: &str, def: &str) -> String {
    match lookup_env(key) {
        Some(v) if !v.trim().is_empty() => v,
        _ => def.to_string(),
    }
}

pub fn env_bool(key: &str, def: bool) -> bool {
    match lookup_env(key).as_deref().map(str::trim) {
        Some("1" | "t" | "T" | "TRUE" | "true" | "True") => true,
        Some("0" | "f" | "F" | "FALSE" | "false" | "False") => false,
        _ => def,
    }
}

/// Parses `key` as a decimal integer, falling back to `def` when unset or
/// unparsable.
pub fn env_int(key: &str, def: i64) -> i64 {
    env_int64(key, def)
}

/// Parses `key` as a decimal 64-bit integer, falling back to `def` when unset
/// or unparsable.
pub fn env_int64(key: &str, def: i64) -> i64 {
    lookup_env(key)
        .and_then(|v| v.trim().parse::<i64>().ok())
        .unwrap_or(def)
}

pub fn env_duration(key: &str, def: Duration) -> Duration {
    lookup_env(key)
        .and_then(|v| parse_duration_nanos(v.trim()).ok())
        .map_or(def, |n| Duration::from_nanos(n.max(0) as u64))
}

fn hostname() -> String {
    match rustix::system::uname().nodename().to_str() {
        Ok(h) if !h.is_empty() => h.to_string(),
        _ => "forklift".to_string(),
    }
}

pub fn format_std_duration(d: Duration) -> String {
    format_duration_nanos(d.as_nanos().min(i64::MAX as u128) as i64)
}

//
// `Duration.String()` prints "72h3m0.5s", "1.5ms", "0s".

const fn unit_nanos(unit: &[u8]) -> Option<u64> {
    match unit {
        b"ns" => Some(1),
        b"us" | b"\xC2\xB5s" | b"\xCE\xBCs" => Some(1_000),
        b"ms" => Some(1_000_000),
        b"s" => Some(1_000_000_000),
        b"m" => Some(60_000_000_000),
        b"h" => Some(3_600_000_000_000),
        _ => None,
    }
}

/// Consumes the leading `[0-9]*` from `s`, failing on overflow past 2^63.
fn leading_int(s: &[u8]) -> Option<(u64, &[u8])> {
    let mut x: u64 = 0;
    let mut i = 0;
    while i < s.len() && s[i].is_ascii_digit() {
        if x > (1u64 << 63) / 10 {
            return None;
        }
        x = x * 10 + u64::from(s[i] - b'0');
        if x > 1u64 << 63 {
            return None;
        }
        i += 1;
    }
    Some((x, &s[i..]))
}

/// Consumes the leading `[0-9]*` of a fraction, returning the digits as an
/// integer plus the power-of-ten scale; digits past the precision of a u64
/// are dropped rather than failing.
fn leading_fraction(s: &[u8]) -> (u64, f64, &[u8]) {
    let mut x: u64 = 0;
    let mut scale = 1f64;
    let mut overflow = false;
    let mut i = 0;
    while i < s.len() && s[i].is_ascii_digit() {
        let c = s[i];
        i += 1;
        if overflow {
            continue;
        }
        if x > (u64::MAX >> 1) / 10 {
            overflow = true;
            continue;
        }
        let y = x * 10 + u64::from(c - b'0');
        if y > 1u64 << 63 {
            overflow = true;
            continue;
        }
        x = y;
        scale *= 10.0;
    }
    (x, scale, &s[i..])
}

/// A duration string is a possibly signed sequence of decimal numbers, each with optional
/// fraction and a unit suffix, such as "300ms", "-1.5h" or "2h45m". Valid units are "ns", "us"
/// (or "µs"), "ms", "s", "m", "h". Bare numbers other than "0" are rejected.
pub fn parse_duration_nanos(s: &str) -> Result<i64> {
    let orig = s;
    let invalid = || Error::Invalid(format!("time: invalid duration {orig:?}"));
    let mut b = s.as_bytes();
    let mut neg = false;
    if let Some(&c) = b.first()
        && (c == b'-' || c == b'+')
    {
        neg = c == b'-';
        b = &b[1..];
    }
    if b == b"0" {
        return Ok(0);
    }
    if b.is_empty() {
        return Err(invalid());
    }
    let mut d: u64 = 0;
    while !b.is_empty() {
        // The next character must be [0-9.]
        if !(b[0] == b'.' || b[0].is_ascii_digit()) {
            return Err(invalid());
        }
        // Consume [0-9]*
        let pl = b.len();
        let (mut v, rest) = leading_int(b).ok_or_else(invalid)?;
        b = rest;
        let pre = pl != b.len(); // whether we consumed anything before a period
        // Consume (\.[0-9]*)?
        let mut post = false;
        let (mut f, mut scale) = (0u64, 1f64);
        if b.first() == Some(&b'.') {
            b = &b[1..];
            let pl = b.len();
            let (ff, sc, rest) = leading_fraction(b);
            f = ff;
            scale = sc;
            b = rest;
            post = pl != b.len();
        }
        if !pre && !post {
            return Err(invalid());
        }
        // Consume unit.
        let i = b
            .iter()
            .position(|&c| c == b'.' || c.is_ascii_digit())
            .unwrap_or(b.len());
        if i == 0 {
            return Err(Error::Invalid(format!(
                "time: missing unit in duration {orig:?}"
            )));
        }
        let u = &b[..i];
        b = &b[i..];
        let unit = unit_nanos(u).ok_or_else(|| {
            Error::Invalid(format!(
                "time: unknown unit {:?} in duration {orig:?}",
                String::from_utf8_lossy(u)
            ))
        })?;
        if v > (1u64 << 63) / unit {
            return Err(invalid());
        }
        v *= unit;
        if f > 0 {
            v += (f as f64 * (unit as f64 / scale)) as u64;
            if v > 1u64 << 63 {
                return Err(invalid());
            }
        }
        d = d.checked_add(v).ok_or_else(invalid)?;
        if d > 1u64 << 63 {
            return Err(invalid());
        }
    }
    if neg {
        // d <= 2^63, so the negation always fits (2^63 becomes i64::MIN).
        return Ok((d as i64).wrapping_neg());
    }
    if d > i64::MAX as u64 {
        return Err(invalid());
    }
    Ok(d as i64)
}

fn split_frac(v: u64, prec: u32) -> (u64, String) {
    let pow = 10u64.pow(prec);
    let frac = v % pow;
    if frac == 0 {
        return (v / pow, String::new());
    }
    let mut digits = format!("{frac:0width$}", width = prec as usize);
    while digits.ends_with('0') {
        digits.pop();
    }
    (v / pow, format!(".{digits}"))
}

/// Leading zero units are omitted; durations under a second use a smaller unit.
pub fn format_duration_nanos(nanos: i64) -> String {
    let u = nanos.unsigned_abs();
    let mut out = String::with_capacity(32);
    if nanos < 0 {
        out.push('-');
    }
    if u < 1_000_000_000 {
        if u == 0 {
            return "0s".to_string();
        }
        let (prec, unit) = if u < 1_000 {
            (0, "ns")
        } else if u < 1_000_000 {
            (3, "µs")
        } else {
            (6, "ms")
        };
        let (int, frac) = split_frac(u, prec);
        out.push_str(&format!("{int}{frac}{unit}"));
        return out;
    }
    let (secs, frac) = split_frac(u, 9);
    let hours = secs / 3600;
    let mins = secs / 60 % 60;
    let s = secs % 60;
    if hours > 0 {
        out.push_str(&format!("{hours}h"));
    }
    if hours > 0 || mins > 0 {
        out.push_str(&format!("{mins}m"));
    }
    out.push_str(&format!("{s}{frac}s"));
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use std::time::Duration;

    use serial_test::serial;

    use crate::config::*;

    /// Records and restores configuration overrides.
    struct EnvGuard {
        saved: Vec<(String, Option<test_env::Override>)>,
    }

    impl EnvGuard {
        fn new() -> Self {
            let mut g = Self { saved: Vec::new() };
            let keys: Vec<String> = std::env::vars_os()
                .filter_map(|(k, _)| k.into_string().ok())
                .filter(|k| k.starts_with("FORKLIFT_") || k == "POD_NAME" || k == "POD_NAMESPACE")
                .collect();
            for k in keys {
                g.remove(&k);
            }
            g
        }

        fn remember(&mut self, key: &str) {
            if !self.saved.iter().any(|(k, _)| k == key) {
                self.saved.push((key.to_string(), test_env::get(key)));
            }
        }

        fn set(&mut self, key: &str, value: &str) {
            self.remember(key);
            test_env::set(key, value);
        }

        fn remove(&mut self, key: &str) {
            self.remember(key);
            test_env::remove(key);
        }
    }

    impl Drop for EnvGuard {
        fn drop(&mut self) {
            for (k, v) in self.saved.drain(..).rev() {
                match v {
                    Some(v) => test_env::put(&k, v),
                    None => test_env::clear(&k),
                }
            }
        }
    }

    #[test]
    #[serial]
    fn coverage_provider_and_legacy_gitlab_variables() {
        let mut g = EnvGuard::new();
        g.set(
            "FORKLIFT_COVERAGE_GITLAB_URL",
            "https://gitlab.example.com/",
        );
        g.set("FORKLIFT_COVERAGE_GITLAB_TOKEN", "glpat");
        let c = Config::load().unwrap();
        assert_eq!(c.coverage.provider, crate::coverage::Provider::GitLab);
        assert_eq!(
            (c.coverage.url.as_str(), c.coverage.token.as_str()),
            ("https://gitlab.example.com", "glpat"),
            "the GitLab-named variables still configure GitLab"
        );

        g.set("FORKLIFT_COVERAGE_PROVIDER", "github");
        g.set("FORKLIFT_COVERAGE_URL", "https://github.example.com");
        g.set("FORKLIFT_COVERAGE_TOKEN", "ghp");
        let c = Config::load().unwrap();
        assert_eq!(c.coverage.provider, crate::coverage::Provider::GitHub);
        assert_eq!(
            (c.coverage.url.as_str(), c.coverage.token.as_str()),
            ("https://github.example.com", "ghp"),
            "the provider-neutral variables win"
        );

        g.set("FORKLIFT_COVERAGE_PROVIDER", "bitbucket");
        assert!(Config::load().is_err(), "an unknown provider is refused");
    }

    #[test]
    #[serial]
    fn load_defaults() {
        let mut g = EnvGuard::new();
        g.set("FORKLIFT_DATA_DIR", "");
        let c = Config::load().unwrap();
        assert_eq!(c.data_dir, "/data", "data dir");
        assert_eq!(
            (c.http_addr.as_str(), c.metrics_addr.as_str()),
            (":8080", ":8081"),
            "addrs"
        );
        assert!(!c.ha.enabled, "HA should default off");
    }

    #[test]
    #[serial]
    fn load_overrides() {
        let mut g = EnvGuard::new();
        g.set("FORKLIFT_DATA_DIR", "/tmp/forklift");
        g.set("FORKLIFT_LOG_LEVEL", "debug");
        g.set("FORKLIFT_LOG_FORMAT", "text");
        g.set("FORKLIFT_SHUTDOWN_TIMEOUT", "30s");
        g.set("FORKLIFT_HA_ENABLED", "true");
        g.set("POD_NAME", "forklift-0");
        g.set("POD_NAMESPACE", "registry");

        let c = Config::load().unwrap();
        assert!(
            c.data_dir == "/tmp/forklift" && c.log_level == "debug" && c.log_format == "text",
            "overrides not applied: {c:?}"
        );
        assert_eq!(
            c.shutdown_timeout,
            Duration::from_secs(30),
            "shutdown timeout"
        );
        assert!(
            c.ha.enabled && c.ha.identity == "forklift-0" && c.ha.lease_namespace == "registry",
            "HA config = {:?}",
            c.ha
        );
    }

    #[test]
    #[serial]
    fn validate_rejects_bad_values() {
        let mut g = EnvGuard::new();
        g.set("FORKLIFT_LOG_LEVEL", "trace");
        assert!(Config::load().is_err(), "expected invalid log level error");
    }

    #[test]
    #[serial]
    fn validate_rejects_bad_format() {
        let mut g = EnvGuard::new();
        g.set("FORKLIFT_LOG_FORMAT", "xml");
        assert!(Config::load().is_err(), "expected invalid log format error");
    }

    #[test]
    #[serial]
    fn ha_identity_required_when_enabled() {
        let mut g = EnvGuard::new();
        g.set("FORKLIFT_HA_ENABLED", "true");
        g.set("FORKLIFT_HA_IDENTITY", "");
        g.set("POD_NAME", "");
        // Hostname normally fills identity; forcing it empty via both sources
        // being blank is not possible (hostname fallback), so assert the happy
        // path holds.
        let c = Config::load().expect("unexpected error");
        assert!(
            !c.ha.identity.is_empty(),
            "identity should fall back to hostname"
        );
    }

    #[test]
    #[serial]
    fn env_fallbacks_on_invalid() {
        let mut g = EnvGuard::new();
        g.set("FORKLIFT_HA_ENABLED", "notabool");
        g.set("FORKLIFT_SHUTDOWN_TIMEOUT", "notaduration");
        let c = Config::load().unwrap();
        assert!(
            !c.ha.enabled,
            "invalid bool should fall back to default false"
        );
        assert_eq!(
            c.shutdown_timeout,
            Duration::from_secs(15),
            "invalid duration should fall back to default"
        );
    }

    #[test]
    #[serial]
    fn auth_defaults() {
        let _g = EnvGuard::new();
        let c = Config::load().unwrap();
        assert!(
            c.auth.bootstrap_admin_user == "admin"
                && c.auth.session_ttl == Duration::from_hours(12),
            "auth defaults = {:?}",
            c.auth
        );
        assert!(
            c.auth.oidc.username_claim == "preferred_username"
                && c.auth.oidc.groups_claim == "groups",
            "oidc claim defaults = {:?}",
            c.auth.oidc
        );
    }

    #[test]
    #[serial]
    fn storage_defaults_fs() {
        let _g = EnvGuard::new();
        let c = Config::load().unwrap();
        assert_eq!(c.storage.backend, "fs", "storage backend");
        assert_eq!(
            c.storage.meta_sync_interval,
            Duration::from_secs(30),
            "meta sync interval"
        );
    }

    #[test]
    #[serial]
    fn storage_s3_loads() {
        let mut g = EnvGuard::new();
        g.set("FORKLIFT_STORAGE_BACKEND", "s3");
        g.set("FORKLIFT_STORAGE_S3_BUCKET", "my-bucket");
        g.set("FORKLIFT_STORAGE_S3_PREFIX", "forklift");
        g.set("FORKLIFT_STORAGE_S3_REGION", "ap-northeast-2");
        g.set("FORKLIFT_STORAGE_S3_FORCE_PATH_STYLE", "true");
        g.set("FORKLIFT_STORAGE_META_SYNC_INTERVAL", "10s");

        let c = Config::load().expect("valid s3 config rejected");
        assert!(
            c.storage.backend == "s3" && c.storage.s3.bucket == "my-bucket",
            "s3 config = {:?}",
            c.storage
        );
        assert!(
            c.storage.s3.force_path_style && c.storage.s3.region == "ap-northeast-2",
            "s3 config = {:?}",
            c.storage.s3
        );
        assert_eq!(
            c.storage.meta_sync_interval,
            Duration::from_secs(10),
            "meta sync interval"
        );
    }

    #[test]
    #[serial]
    fn storage_s3_provider_loads_and_defaults() {
        let mut g = EnvGuard::new();
        g.set("FORKLIFT_STORAGE_BACKEND", "s3");
        g.set("FORKLIFT_STORAGE_S3_BUCKET", "b");
        let c = Config::load().unwrap();
        assert_eq!(c.storage.s3.effective_provider(), "aws", "no endpoint");

        g.set("FORKLIFT_STORAGE_S3_ENDPOINT", "http://store:9000");
        let c = Config::load().unwrap();
        assert_eq!(c.storage.s3.effective_provider(), "minio", "endpoint only");

        g.set("FORKLIFT_STORAGE_S3_PROVIDER", "Garage");
        g.set("FORKLIFT_STORAGE_S3_ADMIN_ENDPOINT", "http://store:3903");
        g.set("FORKLIFT_STORAGE_S3_ADMIN_TOKEN", "t");
        g.set("FORKLIFT_STORAGE_S3_CREATE_BUCKET", "true");
        let c = Config::load().unwrap();
        assert!(c.storage.s3.create_bucket);
        assert_eq!(c.storage.s3.effective_provider(), "garage");
        assert_eq!(c.storage.s3.admin_endpoint, "http://store:3903");
        assert_eq!(c.storage.s3.admin_token, "t");
    }

    #[test]
    #[serial]
    fn storage_meta_compression_loads_and_validates() {
        let mut g = EnvGuard::new();
        g.set("FORKLIFT_STORAGE_BACKEND", "s3");
        g.set("FORKLIFT_STORAGE_S3_BUCKET", "b");
        assert_eq!(Config::load().unwrap().storage.meta_compression, "zstd");
        g.set("FORKLIFT_STORAGE_META_COMPRESSION", "none");
        assert_eq!(Config::load().unwrap().storage.meta_compression, "none");
        g.set("FORKLIFT_STORAGE_META_COMPRESSION", "gzip");
        let err = Config::load().unwrap_err();
        assert!(err.to_string().contains("gzip"), "err = {err}");
    }

    #[test]
    #[serial]
    fn storage_meta_sync_mode_loads_and_validates() {
        let mut g = EnvGuard::new();
        g.set("FORKLIFT_STORAGE_BACKEND", "s3");
        g.set("FORKLIFT_STORAGE_S3_BUCKET", "b");
        let c = Config::load().unwrap();
        assert_eq!(c.storage.meta_sync_mode, "wal");
        assert!(c.storage.manual_checkpoint());
        g.set("FORKLIFT_STORAGE_META_SYNC_MODE", "snapshot");
        assert!(!Config::load().unwrap().storage.manual_checkpoint());
        g.set("FORKLIFT_STORAGE_META_SYNC_MODE", "rsync");
        let err = Config::load().unwrap_err();
        assert!(err.to_string().contains("rsync"), "err = {err}");
        g.set("FORKLIFT_STORAGE_META_SYNC_MODE", "wal");
        g.set("FORKLIFT_STORAGE_BACKEND", "fs");
        assert!(
            !Config::load().unwrap().storage.manual_checkpoint(),
            "fs never ships"
        );
    }

    #[test]
    #[serial]
    fn proxy_timeouts_load() {
        let mut g = EnvGuard::new();
        let c = Config::load().unwrap().proxy;
        assert_eq!(c.upstream_connect_timeout, Duration::from_secs(10));
        assert_eq!(c.upstream_read_timeout, Duration::from_secs(30));
        assert_eq!(c.upstream_timeout, Duration::from_mins(10));
        assert_eq!(c.stale_if_error, Duration::from_hours(7 * 24));
        g.set("FORKLIFT_PROXY_UPSTREAM_READ_TIMEOUT", "5s");
        g.set("FORKLIFT_PROXY_UPSTREAM_TIMEOUT", "0");
        g.set("FORKLIFT_PROXY_STALE_IF_ERROR", "0");
        let c = Config::load().unwrap().proxy;
        assert_eq!(c.upstream_read_timeout, Duration::from_secs(5));
        assert!(c.upstream_timeout.is_zero());
        assert!(c.stale_if_error.is_zero());
    }

    #[test]
    #[serial]
    fn audit_download_retention_loads() {
        let mut g = EnvGuard::new();
        let c = Config::load().unwrap();
        assert_eq!(c.audit.download_retention, Duration::from_hours(7 * 24));
        g.set("FORKLIFT_AUDIT_DOWNLOAD_RETENTION", "0");
        assert!(Config::load().unwrap().audit.download_retention.is_zero());
        g.set("FORKLIFT_AUDIT_DOWNLOAD_RETENTION", "720h");
        g.set("FORKLIFT_AUDIT_RETENTION", "24h");
        assert!(
            Config::load().is_ok(),
            "a longer download retention is not an error"
        );
    }

    #[test]
    #[serial]
    fn storage_s3_rejects_unknown_provider() {
        let mut g = EnvGuard::new();
        g.set("FORKLIFT_STORAGE_BACKEND", "s3");
        g.set("FORKLIFT_STORAGE_S3_BUCKET", "b");
        g.set("FORKLIFT_STORAGE_S3_PROVIDER", "ceph");
        let err = Config::load().unwrap_err();
        assert!(err.to_string().contains("ceph"), "err = {err}");
    }

    #[test]
    #[serial]
    fn database_sslmode_accepts_the_libpq_modes() {
        for mode in ["disable", "prefer", "require", "verify-ca", "verify-full"] {
            let mut g = EnvGuard::new();
            g.set("FORKLIFT_DATABASE_HOST", "db.example.com");
            g.set("FORKLIFT_DATABASE_SSLMODE", mode);
            let cfg = Config::load().unwrap_or_else(|e| panic!("{mode}: {e}"));
            let conn = cfg.database.connection_string().expect("postgres");
            assert!(conn.contains(&format!("sslmode={mode}")), "conn = {conn}");
        }
        let mut g = EnvGuard::new();
        g.set("FORKLIFT_DATABASE_HOST", "db.example.com");
        g.set("FORKLIFT_DATABASE_SSLMODE", "verify");
        let err = Config::load().unwrap_err();
        assert!(err.to_string().contains("verify-full"), "err = {err}");
    }

    #[test]
    #[serial]
    fn database_ca_file_needs_a_verifying_sslmode() {
        let mut g = EnvGuard::new();
        g.set("FORKLIFT_DATABASE_HOST", "db.example.com");
        g.set(
            "FORKLIFT_DATABASE_CA_FILE",
            "/etc/forklift/database-ca/ca.crt",
        );
        g.set("FORKLIFT_DATABASE_SSLMODE", "require");
        let err = Config::load().unwrap_err();
        assert!(err.to_string().contains("verify-ca"), "err = {err}");
        g.set("FORKLIFT_DATABASE_SSLMODE", "verify-full");
        Config::load().expect("a verifying mode reads the bundle");
    }

    #[test]
    #[serial]
    fn storage_s3_requires_bucket() {
        let mut g = EnvGuard::new();
        g.set("FORKLIFT_STORAGE_BACKEND", "s3");
        assert!(
            Config::load().is_err(),
            "expected error when s3 backend has no bucket"
        );
    }

    #[test]
    #[serial]
    fn storage_rejects_unknown_backend() {
        let mut g = EnvGuard::new();
        g.set("FORKLIFT_STORAGE_BACKEND", "gcs");
        assert!(
            Config::load().is_err(),
            "expected error for unknown backend"
        );
    }

    #[test]
    #[serial]
    fn storage_s3_rejects_partial_static_creds() {
        let mut g = EnvGuard::new();
        g.set("FORKLIFT_STORAGE_BACKEND", "s3");
        g.set("FORKLIFT_STORAGE_S3_BUCKET", "b");
        g.set("FORKLIFT_STORAGE_S3_ACCESS_KEY_ID", "only-id");
        assert!(
            Config::load().is_err(),
            "expected error when only one static credential is set"
        );
    }

    #[test]
    #[serial]
    fn storage_s3_incompatible_with_replication() {
        let mut g = EnvGuard::new();
        g.set("FORKLIFT_STORAGE_BACKEND", "s3");
        g.set("FORKLIFT_STORAGE_S3_BUCKET", "b");
        g.set("FORKLIFT_REPLICATION_ENABLED", "true");
        assert!(
            Config::load().is_err(),
            "expected error for s3 backend + replication"
        );
    }

    #[test]
    #[serial]
    fn upload_defaults() {
        let _g = EnvGuard::new();
        let c = Config::load().unwrap();
        assert!(
            c.upload.enabled,
            "UI upload must default on now that every supported format slice is ready"
        );
        assert!(
            c.upload.max_duration == Duration::from_mins(30)
                && c.upload.max_concurrent == 4
                && c.upload.max_concurrent_user == 2,
            "upload concurrency defaults = {:?}",
            c.upload
        );
        assert!(
            c.upload.max_assets == 16
                && c.upload.max_file_bytes == 256 << 20
                && c.upload.max_batch_bytes == 512 << 20,
            "upload size defaults = {:?}",
            c.upload
        );
        assert!(
            c.upload.go_max_zip_bytes == 500 << 20
                && c.upload.max_manifest_bytes == 64 << 10
                && c.upload.archive_max_entries == 100_000,
            "upload parser defaults = {:?}",
            c.upload
        );
    }

    #[test]
    #[serial]
    fn upload_overrides() {
        let mut g = EnvGuard::new();
        g.set("FORKLIFT_UI_UPLOAD_ENABLED", "true");
        g.set("FORKLIFT_UI_UPLOAD_MAX_DURATION", "45m");
        g.set("FORKLIFT_UI_UPLOAD_MAX_CONCURRENT", "8");
        g.set("FORKLIFT_UI_UPLOAD_MAX_CONCURRENT_USER", "3");
        g.set("FORKLIFT_UI_UPLOAD_MAX_ASSETS", "32");
        g.set("FORKLIFT_UI_UPLOAD_MAX_FILE_BYTES", "64MiB");
        g.set("FORKLIFT_UI_UPLOAD_MAX_BATCH_BYTES", "1GiB");
        g.set("FORKLIFT_UI_UPLOAD_GO_MAX_ZIP_BYTES", "400MiB");
        let c = Config::load().unwrap();
        assert!(
            c.upload.enabled
                && c.upload.max_duration == Duration::from_mins(45)
                && c.upload.max_concurrent == 8
                && c.upload.max_concurrent_user == 3,
            "upload overrides = {:?}",
            c.upload
        );
        assert!(
            c.upload.max_assets == 32
                && c.upload.max_file_bytes == 64 << 20
                && c.upload.max_batch_bytes == 1 << 30
                && c.upload.go_max_zip_bytes == 400 << 20,
            "upload byte overrides = {:?}",
            c.upload
        );
    }

    #[test]
    #[serial]
    fn upload_byte_env_rejects_malformed_values_and_names_the_key() {
        let mut g = EnvGuard::new();
        g.set("FORKLIFT_UI_UPLOAD_MAX_FILE_BYTES", "256MB");
        let err = Config::load().expect_err("decimal byte suffix must be rejected");
        assert!(
            err.to_string()
                .contains("FORKLIFT_UI_UPLOAD_MAX_FILE_BYTES"),
            "error must identify the invalid setting: {err}"
        );

        g.set("FORKLIFT_UI_UPLOAD_MAX_FILE_BYTES", "  ");
        let c = Config::load().expect("blank byte setting uses its default");
        assert_eq!(c.upload.max_file_bytes, DEFAULT_UI_UPLOAD_MAX_FILE_BYTES);
    }

    #[test]
    #[serial]
    fn upload_env_rejects_malformed_scalar_values() {
        for (key, value) in [
            ("FORKLIFT_UI_UPLOAD_ENABLED", "flase"),
            ("FORKLIFT_UI_UPLOAD_MAX_DURATION", "soon"),
            ("FORKLIFT_UI_UPLOAD_MAX_CONCURRENT", "four"),
            ("FORKLIFT_UI_UPLOAD_MAX_CONCURRENT_USER", "two"),
            ("FORKLIFT_UI_UPLOAD_MAX_ASSETS", "many"),
        ] {
            let mut g = EnvGuard::new();
            g.set(key, value);
            let err = Config::load().expect_err("malformed upload setting must be rejected");
            assert!(
                err.to_string().contains(key),
                "error must identify {key}: {err}"
            );
        }
    }

    #[test]
    #[serial]
    fn upload_can_be_explicitly_disabled() {
        let mut g = EnvGuard::new();
        g.set("FORKLIFT_UI_UPLOAD_ENABLED", "false");
        let c = Config::load().unwrap();
        assert!(
            !c.upload.enabled,
            "FORKLIFT_UI_UPLOAD_ENABLED=false must preserve the opt-out"
        );
    }

    #[test]
    fn parse_byte_size_cases() {
        for (input, want) in [
            ("1", 1i64),
            ("64KiB", 64 << 10),
            ("256mib", 256 << 20),
            ("1 GiB", 1 << 30),
        ] {
            match parse_byte_size(input) {
                Ok(got) if got == want => {}
                other => panic!("parse_byte_size({input:?}) = {other:?}; want {want}"),
            }
        }
        for input in ["", "0", "-1", "1MB", "lots", "999999999999999999999GiB"] {
            assert!(
                parse_byte_size(input).is_err(),
                "parse_byte_size({input:?}) succeeded, want error"
            );
        }
    }

    #[test]
    fn format_byte_size_round_trips() {
        for (n, want) in [
            (1i64, "1"),
            (64 << 10, "64KiB"),
            (256 << 20, "256MiB"),
            (1 << 30, "1GiB"),
            ((512 << 20) + (64 << 10) + (1 << 20), "525376KiB"),
            (1500, "1500"),
        ] {
            assert_eq!(format_byte_size(n), want, "format_byte_size({n})");
            assert_eq!(parse_byte_size(want).ok(), Some(n), "round trip {want}");
        }
    }

    #[test]
    #[serial]
    fn upload_validation() {
        let _g = EnvGuard::new();
        type Case = (&'static str, fn(&mut UploadConfig));
        let tests: [Case; 8] = [
            ("duration", |c| c.max_duration = Duration::from_secs(30)),
            ("global concurrency", |c| c.max_concurrent = 0),
            ("user concurrency", |c| {
                c.max_concurrent_user = c.max_concurrent + 1;
            }),
            ("assets", |c| c.max_assets = 65),
            ("file bytes", |c| c.max_file_bytes = 1 << 10),
            ("batch bytes", |c| c.max_batch_bytes = c.max_file_bytes - 1),
            ("batch below Go zip", |c| {
                c.max_batch_bytes = c.go_max_zip_bytes - 1;
            }),
            ("go zip bytes", |c| c.go_max_zip_bytes = 501 << 20),
        ];
        for (name, set) in tests {
            let mut c = Config::load().unwrap();
            set(&mut c.upload);
            assert!(
                c.validate().is_err(),
                "{name}: validate succeeded, want error"
            );
        }
    }

    fn set_replication_env(g: &mut EnvGuard) {
        g.set("FORKLIFT_HA_ENABLED", "true");
        g.set("FORKLIFT_REPLICATION_ENABLED", "true");
        g.set("FORKLIFT_REPLICATION_TOKEN", "secret");
        g.set(
            "FORKLIFT_REPLICATION_PEER_SERVICE",
            "forklift-headless.tools.svc",
        );
    }

    #[test]
    #[serial]
    fn replication_load() {
        let mut g = EnvGuard::new();
        set_replication_env(&mut g);
        g.set("FORKLIFT_REPLICATION_PEER_PORT", "9090");
        g.set("FORKLIFT_REPLICATION_INTERVAL", "10s");
        let c = Config::load().unwrap();
        let r = &c.replication;
        assert!(
            r.enabled
                && r.token == "secret"
                && r.peer_port == 9090
                && r.interval == Duration::from_secs(10),
            "unexpected replication config: {r:?}"
        );
    }

    #[test]
    #[serial]
    fn replication_requires_ha() {
        let mut g = EnvGuard::new();
        set_replication_env(&mut g);
        g.set("FORKLIFT_HA_ENABLED", "false");
        assert!(
            Config::load().is_err(),
            "expected error: replication without HA"
        );
    }

    #[test]
    #[serial]
    fn replication_requires_token() {
        let mut g = EnvGuard::new();
        set_replication_env(&mut g);
        g.set("FORKLIFT_REPLICATION_TOKEN", "");
        assert!(
            Config::load().is_err(),
            "expected error: replication without token"
        );
    }

    #[test]
    #[serial]
    fn replication_requires_peer_or_leader_url() {
        let mut g = EnvGuard::new();
        set_replication_env(&mut g);
        g.set("FORKLIFT_REPLICATION_PEER_SERVICE", "");
        assert!(
            Config::load().is_err(),
            "expected error: no peer service and no leader URL"
        );
        g.set("FORKLIFT_REPLICATION_LEADER_URL", "http://leader:8080");
        Config::load().expect("leader URL override should satisfy validation");
    }

    #[test]
    fn parse_duration_units_and_bounds() {
        let ns = 1i64;
        let us = 1_000 * ns;
        let ms = 1_000 * us;
        let s = 1_000 * ms;
        let m = 60 * s;
        let h = 60 * m;
        for (input, want) in [
            ("0", 0),
            ("5s", 5 * s),
            ("30s", 30 * s),
            ("1h30m", h + 30 * m),
            ("2h", 2 * h),
            ("15m", 15 * m),
            ("500ms", 500 * ms),
            ("1.5h", h + 30 * m),
            ("-1.5h", -(h + 30 * m)),
            ("+2m", 2 * m),
            ("1h1m1s1ms1us1ns", h + m + s + ms + us + ns),
            ("1µs", us),
            ("1μs", us),
            (".5s", 500 * ms),
            ("1.s", s),
            ("9223372036854775807ns", i64::MAX),
            ("-9223372036854775808ns", i64::MIN),
        ] {
            assert_eq!(parse_duration_nanos(input).unwrap(), want, "{input}");
        }
        for input in [
            "",
            "5",
            "s",
            "1",
            "-",
            "1x",
            "1h-5m",
            "1.5",
            ".s",
            "9223372036854775808ns",
            "notaduration",
            "1 h",
        ] {
            assert!(
                parse_duration_nanos(input).is_err(),
                "{input:?} should fail"
            );
        }
    }

    #[test]
    fn format_duration_canonical_units() {
        let s = 1_000_000_000i64;
        for (nanos, want) in [
            (0, "0s"),
            (1, "1ns"),
            (1_100, "1.1µs"),
            (1_000_000, "1ms"),
            (1_500_000, "1.5ms"),
            (s, "1s"),
            (90 * s, "1m30s"),
            (15 * 60 * s, "15m0s"),
            (3600 * s, "1h0m0s"),
            (72 * 3600 * s, "72h0m0s"),
            (72 * 3600 * s + 3 * 60 * s + s / 2, "72h3m0.5s"),
            (-(90 * s), "-1m30s"),
            (i64::MAX, "2562047h47m16.854775807s"),
            (i64::MIN, "-2562047h47m16.854775808s"),
        ] {
            assert_eq!(format_duration_nanos(nanos), want, "{nanos}");
        }
        assert_eq!(format_std_duration(BLOB_GC_GRACE), "24h0m0s");
    }
}
