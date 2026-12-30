//! How far each GitLab project of a `PushMirror` has moved to GHES, summed
//! up per GitLab group so the console can drill down.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::view::{Links, Row};

/// Where one project stands on its way from GitLab to GHES.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum Stage {
    /// Not mirrored, or the last push failed.
    Failed,
    /// Has a mirror that never finished a push.
    Pending,
    /// On GHES, with the mirrors turned off by `enabled: false`.
    Paused,
    /// Left out by the spec, with no copy on GHES.
    Excluded,
    /// Left out by the spec, with its content on GHES: the migration is done
    /// and GitLab no longer pushes.
    Migrated,
    /// On GHES, and GitLab pushes every change.
    Synced,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Stages {
    pub synced: usize,
    pub migrated: usize,
    pub pending: usize,
    pub paused: usize,
    pub failed: usize,
    pub excluded: usize,
}

impl Stages {
    const fn add(&mut self, stage: Stage) {
        let n = match stage {
            Stage::Failed => &mut self.failed,
            Stage::Pending => &mut self.pending,
            Stage::Paused => &mut self.paused,
            Stage::Excluded => &mut self.excluded,
            Stage::Migrated => &mut self.migrated,
            Stage::Synced => &mut self.synced,
        };
        *n += 1;
    }
}

impl FromIterator<Stage> for Stages {
    fn from_iter<T: IntoIterator<Item = Stage>>(iter: T) -> Self {
        let mut out = Self::default();
        for stage in iter {
            out.add(stage);
        }
        out
    }
}

/// The projects of one `PushMirror` by stage.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Migration {
    /// The source GitLab group, empty with `allGroups`.
    pub root: String,
    /// The GHES organization that receives the repositories.
    pub organization: String,
    pub stages: Stages,
    /// Whether the migrated and excluded projects are known. They are kept in
    /// memory, so a restarted operator learns them on its first pass.
    pub complete: bool,
}

/// A GitLab group below the one shown, with every project under it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Group {
    pub name: String,
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    pub stages: Stages,
}

/// One level of the drill-down.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Level {
    /// The GitLab group shown, empty for every group.
    pub group: String,
    /// Every project under the group.
    pub stages: Stages,
    /// The groups right below, empty while a search or stage filter lists
    /// the projects of every group below at once.
    pub groups: Vec<Group>,
}

/// The rest of `path` below `group`, compared case-insensitively like GitLab.
fn below<'a>(path: &'a str, group: &str) -> Option<&'a str> {
    if group.is_empty() {
        return Some(path);
    }
    let (head, rest) = path.split_at_checked(group.len())?;
    rest.strip_prefix('/')
        .filter(|_| head.eq_ignore_ascii_case(group))
}

/// Narrows `rows` to one level. With `flat` every project under the group
/// stays, otherwise only those directly in it, next to the groups below. A
/// project outside `root`, such as one that moved away and kept its mirror,
/// shows at the root.
pub fn drill(
    rows: &mut Vec<Row>,
    root: &str,
    group: Option<&str>,
    flat: bool,
    links: &Links,
) -> Level {
    let group = group.unwrap_or(root).trim_matches('/');
    let at_root = group.eq_ignore_ascii_case(root);
    rows.retain(|r| below(&r.name, group).is_some() || (at_root && below(&r.name, root).is_none()));
    let stages = rows.iter().filter_map(|r| r.stage).collect();
    let mut groups: BTreeMap<String, Vec<Stage>> = BTreeMap::new();
    if !flat {
        rows.retain(|r| {
            let Some((child, _)) = below(&r.name, group).and_then(|rest| rest.split_once('/'))
            else {
                return true;
            };
            groups.entry(child.to_string()).or_default().extend(r.stage);
            false
        });
    }
    Level {
        group: group.to_string(),
        stages,
        groups: groups
            .into_iter()
            .map(|(name, stages)| {
                let path = if group.is_empty() {
                    name.clone()
                } else {
                    format!("{group}/{name}")
                };
                Group {
                    url: links.gitlab(&path),
                    name,
                    path,
                    stages: stages.into_iter().collect(),
                }
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::console::Settings;
    use crate::console::view::Tone;

    fn row(name: &str, stage: Stage) -> Row {
        Row {
            name: name.into(),
            url: None,
            target: None,
            target_url: None,
            role: None,
            tone: Tone::Ok,
            detail: None,
            time: None,
            stage: Some(stage),
            ci: None,
            target_ci: None,
        }
    }

    fn rows() -> Vec<Row> {
        vec![
            row("platform/api", Stage::Synced),
            row("platform/backend/billing", Stage::Migrated),
            row("platform/backend/core/ledger", Stage::Failed),
            row("platform/tools/cli", Stage::Excluded),
            row("moved/app", Stage::Failed),
        ]
    }

    fn links() -> Links {
        Links::new(&Settings {
            ghes_url: "https://github.example.com".into(),
            gitlab_url: Some("https://gitlab.example.com".into()),
            actions_source_url: "https://github.com".into(),
            manual_sync: true,
        })
    }

    fn names(rows: &[Row]) -> Vec<&str> {
        rows.iter().map(|r| r.name.as_str()).collect()
    }

    #[test]
    fn a_level_lists_its_own_projects_and_sums_up_the_groups_below() {
        let mut r = rows();
        let level = drill(&mut r, "Platform", None, false, &links());
        assert_eq!(names(&r), ["platform/api", "moved/app"]);
        assert_eq!((level.stages.failed, level.stages.migrated), (2, 1));
        let groups: Vec<_> = level.groups.iter().map(|g| g.name.as_str()).collect();
        assert_eq!(groups, ["backend", "tools"]);
        assert_eq!(
            level.groups[0].url.as_deref(),
            Some("https://gitlab.example.com/Platform/backend")
        );
        assert_eq!(
            level.groups[0].stages,
            Stages {
                migrated: 1,
                failed: 1,
                ..Stages::default()
            }
        );

        let mut r = rows();
        let level = drill(
            &mut r,
            "platform",
            Some("platform/backend"),
            false,
            &links(),
        );
        assert_eq!(names(&r), ["platform/backend/billing"]);
        assert_eq!(level.groups[0].path, "platform/backend/core");
    }

    #[test]
    fn a_flat_level_lists_every_project_below() {
        let mut r = rows();
        let level = drill(&mut r, "platform", Some("platform/backend"), true, &links());
        assert_eq!(
            names(&r),
            ["platform/backend/billing", "platform/backend/core/ledger"]
        );
        assert_eq!(level.groups, []);
    }

    #[test]
    fn every_group_starts_at_the_top_level_groups() {
        let mut r = rows();
        let level = drill(&mut r, "", None, false, &links());
        assert_eq!(names(&r), Vec::<&str>::new());
        let paths: Vec<_> = level.groups.iter().map(|g| g.path.as_str()).collect();
        assert_eq!(paths, ["moved", "platform"]);
        assert_eq!(below("platformer/x", "platform"), None);
    }
}
