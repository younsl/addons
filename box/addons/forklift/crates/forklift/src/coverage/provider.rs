//! Which Git hosting product the scan reads from.

use serde::{Deserialize, Serialize};

/// Provider is the Git host behind the scan. Each speaks its own REST API, so
/// the provider decides the API base, the credential header and every path.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    #[default]
    GitLab,
    /// GitHub Enterprise Server, or github.com.
    GitHub,
}

pub const PROVIDER_GITLAB: &str = "gitlab";
pub const PROVIDER_GITHUB: &str = "github";

impl Provider {
    /// Parses the configured name. Empty means GitLab, the provider every
    /// deployment used before the choice existed.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "" | PROVIDER_GITLAB => Some(Self::GitLab),
            PROVIDER_GITHUB | "ghes" => Some(Self::GitHub),
            _ => None,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::GitLab => PROVIDER_GITLAB,
            Self::GitHub => PROVIDER_GITHUB,
        }
    }

    /// The REST API base for a web base URL such as https://git.example.com.
    /// github.com is the one host whose API lives on another name.
    pub fn api_base(self, web_url: &str) -> String {
        match self {
            Self::GitLab => format!("{web_url}/api/v4"),
            Self::GitHub if is_github_dot_com(web_url) => "https://api.github.com".to_string(),
            Self::GitHub => format!("{web_url}/api/v3"),
        }
    }

    /// The GraphQL endpoint, which GitHub serves beside its REST API.
    pub fn graphql_url(self, web_url: &str) -> String {
        match self {
            Self::GitHub if is_github_dot_com(web_url) => {
                "https://api.github.com/graphql".to_string()
            }
            _ => format!("{web_url}/api/graphql"),
        }
    }

    /// What the access token needs, for the message a rejected token gets.
    pub const fn token_scope_hint(self) -> &'static str {
        match self {
            Self::GitLab => "it needs read_api on the projects to scan",
            Self::GitHub => {
                "it needs the repo scope (classic) or Contents and Metadata read (fine-grained) on the repositories to scan"
            }
        }
    }
}

fn is_github_dot_com(web_url: &str) -> bool {
    url::Url::parse(web_url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
        .is_some_and(|h| h == "github.com" || h == "www.github.com")
}

#[cfg(test)]
mod tests {
    use super::Provider;

    #[test]
    fn parse_defaults_to_gitlab_and_rejects_unknown() {
        assert_eq!(Provider::parse(""), Some(Provider::GitLab));
        assert_eq!(Provider::parse("GitLab"), Some(Provider::GitLab));
        assert_eq!(Provider::parse("github"), Some(Provider::GitHub));
        assert_eq!(Provider::parse("ghes"), Some(Provider::GitHub));
        assert_eq!(Provider::parse("bitbucket"), None);
    }

    #[test]
    fn api_base_per_provider() {
        assert_eq!(
            Provider::GitLab.api_base("https://gitlab.example.com"),
            "https://gitlab.example.com/api/v4"
        );
        assert_eq!(
            Provider::GitHub.api_base("https://github.example.com"),
            "https://github.example.com/api/v3"
        );
        assert_eq!(
            Provider::GitHub.graphql_url("https://github.example.com"),
            "https://github.example.com/api/graphql"
        );
        assert_eq!(
            Provider::GitHub.api_base("https://github.com"),
            "https://api.github.com"
        );
        assert_eq!(
            Provider::GitHub.graphql_url("https://github.com"),
            "https://api.github.com/graphql"
        );
    }
}
