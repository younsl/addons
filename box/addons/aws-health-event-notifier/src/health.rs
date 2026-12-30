//! Domain types for an AWS Health event, populated from the Health API.

use clap::ValueEnum;
use serde::{Deserialize, Serialize};

/// Which accounts one release reads events for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "camelCase")]
pub enum OperationMode {
    /// The account the AWS credentials belong to.
    #[default]
    Account,
    /// Every account in the AWS organization, from a delegated administrator account.
    Organization,
}

impl OperationMode {
    #[allow(clippy::trivially_copy_pass_by_ref)] // signature required by serde
    pub const fn is_account(&self) -> bool {
        matches!(self, Self::Account)
    }

    /// The configuration value, for logs.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Account => "account",
            Self::Organization => "organization",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum AffectedAccounts {
    /// Account mode. Messages use the label resolved at startup.
    #[default]
    Own,
    /// A public event, not tied to an account.
    Public,
    Specific(Vec<AccountRef>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountRef {
    pub id: String,
    pub name: Option<String>,
}

impl AccountRef {
    /// "name (id)", or the id alone when the name is unknown.
    pub fn label(&self) -> String {
        self.name
            .as_deref()
            .map_or_else(|| self.id.clone(), |name| format!("{name} ({})", self.id))
    }
}

#[derive(Debug, Clone)]
pub struct HealthEvent {
    pub accounts: AffectedAccounts,
    pub region: Option<String>,
    pub detail: HealthDetail,
}

#[derive(Debug, Clone)]
pub struct HealthDetail {
    pub event_arn: Option<String>,
    pub service: Option<String>,
    pub event_type_code: Option<String>,
    pub event_type_category: Option<String>,
    pub start_time: Option<String>,
    pub end_time: Option<String>,
    pub last_updated_time: Option<String>,
    pub status_code: Option<String>,
    pub event_description: Vec<EventDescription>,
    pub affected_entities: Vec<AffectedEntity>,
}

#[derive(Debug, Clone)]
pub struct EventDescription {
    pub language: Option<String>,
    pub latest_description: Option<String>,
}

#[derive(Debug, Clone)]
pub struct AffectedEntity {
    pub entity_value: Option<String>,
    pub status: Option<String>,
    /// Owning account ID. Set in organization mode only.
    pub account: Option<String>,
}

impl HealthDetail {
    /// Best-effort English description; falls back to the first available language.
    pub fn description(&self) -> Option<&str> {
        self.event_description
            .iter()
            .find(|d| matches!(d.language.as_deref(), Some("en")))
            .or_else(|| self.event_description.first())
            .and_then(|d| d.latest_description.as_deref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn detail(descs: Vec<EventDescription>) -> HealthDetail {
        HealthDetail {
            event_arn: None,
            service: None,
            event_type_code: None,
            event_type_category: None,
            start_time: None,
            end_time: None,
            last_updated_time: None,
            status_code: None,
            event_description: descs,
            affected_entities: vec![],
        }
    }

    #[test]
    fn mode_is_logged_as_its_configuration_value() {
        for mode in OperationMode::value_variants() {
            let value = mode.to_possible_value().unwrap();
            assert_eq!(mode.as_str(), value.get_name());
        }
    }

    #[test]
    fn description_prefers_english() {
        let d = detail(vec![
            EventDescription {
                language: Some("ja".into()),
                latest_description: Some("日本語".into()),
            },
            EventDescription {
                language: Some("en".into()),
                latest_description: Some("english".into()),
            },
        ]);
        assert_eq!(d.description(), Some("english"));
    }

    #[test]
    fn description_falls_back_to_first() {
        let d = detail(vec![EventDescription {
            language: Some("ja".into()),
            latest_description: Some("日本語".into()),
        }]);
        assert_eq!(d.description(), Some("日本語"));
    }

    #[test]
    fn description_none_when_empty() {
        assert_eq!(detail(vec![]).description(), None);
    }
}
