//! Measures how much of an organisation's source actually routes through this
//! forklift: it walks a GitLab or GitHub instance, reads each project's CI and
//! package-manager configuration, and reports which projects point their builds
//! at the forklift host. Results feed a console dashboard and a scheduled alarm
//! listing the projects still to migrate.
//!
//! This file is the scanner itself: what it is configured with, the picture it
//! holds in memory, and how that picture is loaded and persisted. The crawl that
//! fills it in is in `scan.rs`.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};

use crate::leaderjob::{self, JobState};

pub mod adaptive;
pub mod check;
pub mod client;
pub mod cluster;
pub mod cron;
pub mod evidence;
pub mod github;
pub mod gitlab;
pub mod host;
pub mod mute;
pub mod pipeline;
pub mod provider;
pub mod scan;
pub mod source;
pub mod types;
pub mod views;

pub use client::{ApiClient, ApiOptions, get_pages, new_api_client};
pub use cron::{DEFAULT_CRON, DEFAULT_TIMEZONE, Schedule, parse_schedule};
pub use host::{
    GitLabCheck, HostCheck, host_from_url, is_external_domain, lookup_host, normalize_gitlab_url,
    normalize_host, validate_gitlab_url, validate_match_host,
};
pub use mute::{
    MUTE_SCOPE_CI, MUTE_SCOPE_REGISTRY, MuteScopes, MutedProject, parse_mute_scopes, verdict_for,
};
pub use provider::Provider;
pub use source::{SourceClient, new_source_client};
pub use types::*;
pub use views::{Overview, ProjectDetail};

/// Errors this package returns.
///
/// An empty repository, a branch without a tree and a project the token cannot read all arrive
/// this way.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The bare sentinel, returned where the caller has nothing to add.
    #[error("not found")]
    NotFound,
    /// The sentinel with the request that produced it.
    #[error("not found: {path} returned {status}")]
    NotFoundAt { path: String, status: u16 },
    /// A cron expression or timezone that does not parse.
    #[error("{0}")]
    Cron(String),
    /// A transport-level HTTP failure.
    #[error("{0}")]
    Http(String),
    /// A malformed JSON response or stored payload.
    #[error("{0}")]
    Json(#[from] serde_json::Error),
    /// The store refused a read or a write.
    #[error("{0}")]
    Store(String),
    /// The scan was cancelled.
    #[error("context canceled")]
    Cancelled,
    #[error("{0}")]
    Msg(String),
}

impl Error {
    /// True for either not-found variant, which is what `errors.Is(err,
    /// ErrNotFound)` tested.
    pub const fn is_not_found(&self) -> bool {
        matches!(self, Self::NotFound | Self::NotFoundAt { .. })
    }
}

impl From<crate::meta::Error> for Error {
    fn from(e: crate::meta::Error) -> Self {
        Self::Store(e.to_string())
    }
}

/// The package result type.
///
/// The `Result` name belongs to a completed scan; fallible operations use `Res`.
pub type Res<T> = std::result::Result<T, Error>;

/// Store is the persistence the scanner needs. It is a trait so the scanner can
/// be exercised without a database.
///
#[async_trait]
pub trait Store: Send + Sync {
    async fn read_coverage_settings(&self) -> Res<Option<Settings>>;
    async fn read_coverage_result(&self) -> Res<Option<Result>>;
    async fn write_coverage_result(&self, r: Result) -> Res<()>;
    async fn add_coverage_snapshot(&self, s: Snapshot) -> Res<()>;
    async fn list_coverage_muted(&self) -> Res<Vec<MutedProject>>;
    async fn add_coverage_muted(&self, project_path: &str, by: &str, scopes: MuteScopes)
    -> Res<()>;
    async fn remove_coverage_muted(&self, project_path: &str) -> Res<()>;
    async fn read_scan_job(&self) -> Res<JobState>;
    async fn request_scan_job(&self, by: &str) -> Res<()>;
    async fn take_scan_job_request(&self) -> Res<Option<JobState>>;
    async fn write_scan_job_progress(&self, progress: &str) -> Res<()>;
    async fn finish_scan_job(&self, error: &str) -> Res<()>;
}

/// The metadata store speaks the scanner's Store trait directly; the SQL lives
/// in `src/meta/_coverage_needs.rs`.
#[async_trait]
impl Store for crate::meta::Store {
    async fn read_coverage_settings(&self) -> Res<Option<Settings>> {
        Ok(Self::read_coverage_settings(self).await?)
    }
    async fn read_coverage_result(&self) -> Res<Option<Result>> {
        Ok(Self::read_coverage_result(self).await?)
    }
    async fn write_coverage_result(&self, r: Result) -> Res<()> {
        Ok(Self::write_coverage_result(self, r).await?)
    }
    async fn add_coverage_snapshot(&self, s: Snapshot) -> Res<()> {
        Ok(Self::add_coverage_snapshot(self, s).await?)
    }
    async fn list_coverage_muted(&self) -> Res<Vec<MutedProject>> {
        Ok(Self::list_coverage_muted(self).await?)
    }
    async fn add_coverage_muted(
        &self,
        project_path: &str,
        by: &str,
        scopes: MuteScopes,
    ) -> Res<()> {
        Ok(Self::add_coverage_muted(self, project_path, by, scopes).await?)
    }
    async fn remove_coverage_muted(&self, project_path: &str) -> Res<()> {
        Ok(Self::remove_coverage_muted(self, project_path).await?)
    }
    async fn read_scan_job(&self) -> Res<JobState> {
        Ok(self.read_leader_job(leaderjob::COVERAGE_SCAN).await?)
    }
    async fn request_scan_job(&self, by: &str) -> Res<()> {
        Ok(self
            .request_leader_job(leaderjob::COVERAGE_SCAN, by)
            .await?)
    }
    async fn take_scan_job_request(&self) -> Res<Option<JobState>> {
        Ok(self
            .take_leader_job_request(leaderjob::COVERAGE_SCAN)
            .await?)
    }
    async fn write_scan_job_progress(&self, progress: &str) -> Res<()> {
        Ok(self
            .write_leader_job_progress(leaderjob::COVERAGE_SCAN, progress)
            .await?)
    }
    async fn finish_scan_job(&self, error: &str) -> Res<()> {
        Ok(self
            .finish_leader_job(leaderjob::COVERAGE_SCAN, error)
            .await?)
    }
}

/// Result is a completed scan as it is persisted, so a restart shows the
/// previous result instead of an empty page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Result {
    // Rows written by earlier releases store an empty list as `null`.
    #[serde(default, deserialize_with = "crate::repoconfig::null_default")]
    pub projects: Vec<Project>,
    #[serde(default, deserialize_with = "crate::repoconfig::null_default")]
    pub excluded_projects: Vec<ExcludedProject>,
    #[serde(with = "types::go_time")]
    pub scanned_at: DateTime<Utc>,
    pub duration_ms: i64,
    /// TriggeredBy names whoever asked for the scan: a username for a manual
    /// run, or "schedule" / "startup" for the two automatic ones.
    pub triggered_by: String,
    pub forklift_host: String,
}

impl Default for Result {
    fn default() -> Self {
        Self {
            projects: Vec::new(),
            excluded_projects: Vec::new(),
            scanned_at: types::zero_time(),
            duration_ms: 0,
            triggered_by: String::new(),
            forklift_host: String::new(),
        }
    }
}

/// Trigger values recorded on a result.
pub const TRIGGER_SCHEDULE: &str = "schedule";
pub const TRIGGER_STARTUP: &str = "startup";
/// The attribution a scan somebody asked for carries when no username is available.
pub const TRIGGER_MANUAL: &str = "manual";

/// ScannerOptions configures a [`Scanner`].
pub struct ScannerOptions {
    pub store: Arc<dyn Store>,
    /// Enabled is the explicit opt-in. Without it the scanner refuses to crawl
    /// even with a URL and token present, so a Git credential that happens to
    /// be in the environment never turns into traffic against that instance.
    pub enabled: bool,
    /// Provider is the Git host product the URL points at.
    pub provider: Provider,
    /// GitURL is the Git host's web base, e.g. "https://git.example.com". It
    /// comes from the environment together with the token, so the pair that
    /// reaches the host is one deployment decision. Empty disables scanning.
    pub git_url: String,
    /// GitToken is an access token that can read the projects to scan. It
    /// comes from the environment and is never persisted or returned.
    pub git_token: String,
    /// ForkliftHost is the host builds must reference to count, derived by the
    /// caller from FORKLIFT_EXTERNAL_URL. It is not a setting: the server knows
    /// what it is called, so nobody retypes it.
    pub forklift_host: String,
}

pub(crate) struct ScannerState {
    pub(crate) settings: Settings,
    /// muted holds, per project path, which checks an operator has waived. A
    /// project with every check muted is out of the measurement entirely.
    pub(crate) muted: HashMap<String, MuteScopes>,
    pub(crate) projects: Vec<Project>,
    pub(crate) excluded_projects: Vec<ExcludedProject>,
    pub(crate) last_scanned_at: Option<DateTime<Utc>>,
    pub(crate) last_duration_ms: i64,
    pub(crate) last_triggered_by: String,
    pub(crate) last_scan_error: String,
    pub(crate) scanning: bool,
    pub(crate) progress: Option<Progress>,
    /// The scan as the store last reported it, which is how a pod that does
    /// not run scans sees the one the leader runs. Read only when `shared`.
    pub(crate) remote: JobState,
    /// Scan outcomes since start, and the concurrency the last crawl settled on.
    /// Kept here rather than in a metrics module so this one stays free of a
    /// Prometheus dependency; the binary adapts them onto a collector.
    pub(crate) scans_succeeded: i64,
    pub(crate) scans_failed: i64,
    pub(crate) last_concurrency: i64,
    pub(crate) peak_concurrency: i64,
}

/// Scanner walks the Git host and holds the current coverage picture in memory,
/// persisting each completed scan through the store.
pub struct Scanner {
    pub(crate) store: Arc<dyn Store>,
    pub(crate) enabled: bool,
    pub(crate) provider: Provider,
    pub(crate) git_url: String,
    pub(crate) git_token: String,
    pub(crate) forklift_host: String,
    pub(crate) state: RwLock<ScannerState>,
    /// scan_mu serialises whole scans. The `scanning` flag reports the state to
    /// the console; this is what actually prevents two overlapping crawls.
    pub(crate) scan_mu: tokio::sync::Mutex<()>,
    /// Set when several pods share the store, see [`crate::leaderjob`].
    pub(crate) shared: AtomicBool,
}

impl Scanner {
    /// NewScanner builds a scanner. Call [`Scanner::load`] before serving to
    /// bring the stored settings, exclusions and last result into memory.
    pub fn new(o: ScannerOptions) -> Arc<Self> {
        Arc::new(Self {
            store: o.store,
            enabled: o.enabled,
            provider: o.provider,
            git_url: normalize_gitlab_url(&o.git_url),
            git_token: o.git_token,
            forklift_host: host_from_url(&o.forklift_host),
            state: RwLock::new(ScannerState {
                settings: default_settings(),
                muted: HashMap::new(),
                projects: Vec::new(),
                excluded_projects: Vec::new(),
                last_scanned_at: None,
                last_duration_ms: 0,
                last_triggered_by: String::new(),
                last_scan_error: String::new(),
                scanning: false,
                progress: None,
                remote: JobState::default(),
                scans_succeeded: 0,
                scans_failed: 0,
                last_concurrency: 0,
                peak_concurrency: 0,
            }),
            scan_mu: tokio::sync::Mutex::new(()),
            shared: AtomicBool::new(false),
        })
    }

    /// DefaultForkliftHost returns the host derived from the external URL, which
    /// is what an empty setting falls back to. The console needs it separately
    /// from the effective value so it can say whether clearing the field would
    /// leave the scan with nothing to match.
    pub fn default_forklift_host(&self) -> String {
        self.forklift_host.clone()
    }

    /// MatchHost is the name that counts as forklift: what an administrator
    /// saved, or the host derived from the external URL when they never had to.
    pub fn match_host(&self) -> String {
        let saved = self.settings().forklift_host;
        if !saved.is_empty() {
            return saved;
        }
        self.forklift_host.clone()
    }

    /// GitURL is the Git host's web base the scan reads from, supplied by the
    /// deployment.
    pub fn git_url(&self) -> String {
        self.git_url.clone()
    }

    /// Provider is the Git host product, supplied by the deployment.
    pub const fn provider(&self) -> Provider {
        self.provider
    }

    /// Enabled reports whether coverage scanning is both switched on and pointed
    /// at a Git host it can authenticate to. All three are required: the
    /// switch so the crawl is deliberate, the URL and token so there is
    /// something to crawl.
    pub const fn enabled(&self) -> bool {
        self.enabled && self.credentials_present()
    }

    /// CredentialsPresent reports whether a Git host URL and token are
    /// configured, regardless of the switch. It separates "turned off" from
    /// "not set up" so the console and the startup log can say which one applies.
    pub const fn credentials_present(&self) -> bool {
        !self.git_url.is_empty() && !self.git_token.is_empty()
    }

    /// Load reads settings, the muted projects and the last stored result into
    /// memory. Called at boot and after an administrator saves.
    pub async fn load(&self) -> Res<()> {
        self.refresh_settings().await?;
        self.refresh_muted().await?;
        self.restore_last_result().await
    }

    /// RefreshSettings re-reads the stored settings. An unsaved forklift host
    /// falls back to the one derived from the external URL, so coverage works
    /// out of the box on a deployment that set FORKLIFT_EXTERNAL_URL.
    pub async fn refresh_settings(&self) -> Res<()> {
        let stored = self
            .store
            .read_coverage_settings()
            .await?
            .unwrap_or_else(default_settings);
        self.state.write().settings = stored;
        Ok(())
    }

    /// Settings returns the effective settings.
    pub fn settings(&self) -> Settings {
        self.state.read().settings.clone()
    }

    /// Configured reports whether a host is known to match against, without
    /// which no body can match and every scan would report zero coverage. It is
    /// false only when FORKLIFT_EXTERNAL_URL is unset and nothing was saved.
    pub fn configured(&self) -> bool {
        !self.match_host().is_empty()
    }

    /// Scanning reports whether a scan is in flight or requested, on this pod
    /// or, when the store is shared, on the leader.
    pub fn scanning(&self) -> bool {
        let state = self.state.read();
        state.scanning || (self.shared() && state.remote.active(Utc::now()))
    }

    /// Reports whether this process is running a scan.
    pub fn scanning_here(&self) -> bool {
        self.state.read().scanning
    }

    pub fn next_run_at(&self, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        let cfg = self.settings();
        if !cfg.auto_scan_enabled {
            return None;
        }
        let sched = parse_schedule(&cfg.scan_cron, &cfg.timezone).ok()?;
        sched.next(now)
    }

    /// Brings this process in line with what another pod saved: settings,
    /// muted projects and the last scan result. The scanner keeps all three
    /// in memory, so when several pods serve, a scan run by the worker or a
    /// setting saved through one API pod would otherwise stay invisible to the
    /// others until they restart. Skipped while a scan runs here, since that
    /// scan is about to replace the result.
    pub async fn sync_from_store(&self) -> Res<()> {
        if self.scanning_here() {
            return Ok(());
        }
        self.refresh_settings().await?;
        self.refresh_muted().await?;
        self.apply_stored_result().await.map(|_| ())
    }

    pub(crate) async fn restore_last_result(&self) -> Res<()> {
        if let Some((projects, scanned_at)) = self.apply_stored_result().await? {
            tracing::info!(
                projects,
                scanned_at = %crate::meta::time::format_time(scanned_at),
                "coverage: restored last scan"
            );
        }
        Ok(())
    }

    /// Loads the stored scan result into memory and returns its project count
    /// and scan time, or `None` when nothing was stored yet.
    async fn apply_stored_result(&self) -> Res<Option<(usize, DateTime<Utc>)>> {
        let Some(stored) = self.store.read_coverage_result().await? else {
            return Ok(None);
        };
        let projects_len = stored.projects.len();
        let scanned_at = stored.scanned_at;
        {
            let mut state = self.state.write();
            state.projects = stored.projects;
            // The stored verdicts were derived under whatever was muted at the
            // time, so they are restamped against what is muted now.
            for i in 0..state.projects.len() {
                let muted = state
                    .muted
                    .get(&state.projects[i].path)
                    .copied()
                    .unwrap_or_default();
                mute::apply_muted(&mut state.projects[i], muted);
            }
            state.excluded_projects = stored.excluded_projects;
            state.last_scanned_at = Some(stored.scanned_at);
            state.last_duration_ms = stored.duration_ms;
            state.last_triggered_by = stored.triggered_by;
        }
        Ok(Some((projects_len, scanned_at)))
    }

    pub(crate) fn new_client(&self) -> SourceClient {
        self.new_client_with(tokio_util::sync::CancellationToken::new())
    }

    /// The same client bound to a caller-owned cancellation token, which is how
    /// the crawl stops every in-flight request at once.
    pub(crate) fn new_client_with(
        &self,
        cancel: tokio_util::sync::CancellationToken,
    ) -> SourceClient {
        new_source_client(self.provider, &self.git_url, &self.git_token, cancel)
    }

    pub(crate) async fn persist(&self) -> Res<()> {
        let r = {
            let state = self.state.read();
            let Some(scanned_at) = state.last_scanned_at else {
                return Ok(());
            };
            Result {
                projects: state.projects.clone(),
                excluded_projects: state.excluded_projects.clone(),
                scanned_at,
                duration_ms: state.last_duration_ms,
                triggered_by: state.last_triggered_by.clone(),
                forklift_host: String::new(),
            }
        };
        // MatchHost takes the read lock itself, so it is resolved outside the
        // block above rather than deadlocking on a re-entrant read.
        let r = Result {
            forklift_host: self.match_host(),
            ..r
        };
        self.store.write_coverage_result(r).await
    }

    /// ScanStats returns the scan counters and the last crawl's concurrency.
    pub fn scan_stats(&self) -> ScanStats {
        let state = self.state.read();
        ScanStats {
            succeeded: state.scans_succeeded,
            failed: state.scans_failed,
            last_concurrency: state.last_concurrency,
            peak_concurrency: state.peak_concurrency,
        }
    }
}

/// ScanStats reports how the scanner itself has been behaving, as opposed to
/// what it measured. Exported for the metrics collector, which is why this
/// module stays free of a Prometheus dependency: the binary adapts these onto it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScanStats {
    /// Succeeded and Failed count completed scan attempts since process start.
    pub succeeded: i64,
    pub failed: i64,
    /// LastConcurrency and PeakConcurrency are what the adaptive limiter settled
    /// on during the last completed crawl. There is no rate setting, so this is
    /// the only way to see what rate the Git host actually tolerated.
    pub last_concurrency: i64,
    pub peak_concurrency: i64,
}
