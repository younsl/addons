//! Custom resources: `Team`, `Organization`, `PushMirror`, and
//! `ActionsSync`.

mod actions_sync;
pub mod chart;
mod organization;
mod push_mirror;
mod team;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub use actions_sync::{
    ActionRepository, ActionVisibility, ActionsSync, ActionsSyncSpec, ActionsSyncStatus,
    RepositoryIssue, SyncedRepository,
};
pub use organization::{
    Organization, OrganizationSpec, OrganizationStatus, RoleGrant, RoleGrantStatus,
};
pub use push_mirror::{
    GhesTarget, GitLabSource, ProjectIssue, ProjectMirror, PushMirror, PushMirrorSpec,
    PushMirrorStatus, Visibility,
};
pub use team::{DeletionPolicy, NotificationSetting, Privacy, Team, TeamSpec, TeamStatus};

/// GitHub logins and organization names: alphanumerics and single hyphens,
/// neither leading nor trailing.
pub const LOGIN_PATTERN: &str = r"^[A-Za-z0-9]([A-Za-z0-9-]*[A-Za-z0-9])?$";

/// A login the operator could not apply, or is waiting for, with the reason.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserIssue {
    pub login: String,
    pub reason: String,
}
