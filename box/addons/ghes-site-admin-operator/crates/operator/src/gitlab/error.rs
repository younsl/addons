use std::time::Duration;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("build the GitLab HTTP client: {0}")]
    Client(#[source] reqwest::Error),

    #[error("read CA bundle {path}: {source}")]
    CaFile {
        path: String,
        #[source]
        source: std::io::Error,
    },

    #[error("parse CA bundle {path}: {source}")]
    CaParse {
        path: String,
        #[source]
        source: reqwest::Error,
    },

    #[error("GitLab {method} {path}: {source}")]
    Transport {
        method: String,
        path: String,
        #[source]
        source: reqwest::Error,
    },

    #[error("GitLab {method} {path} returned {status}: {message}")]
    Api {
        method: String,
        path: String,
        status: u16,
        message: String,
    },

    #[error("GitLab {method} {path} is rate limited, retry in {}s", retry_after.as_secs())]
    RateLimited {
        method: String,
        path: String,
        retry_after: Duration,
    },

    #[error(
        "GitLab {path} has more than {pages} pages, narrow the source with exclude or a smaller group"
    )]
    TooManyPages { path: String, pages: usize },

    #[error("decode the GitLab {method} {path} response: {source}")]
    Decode {
        method: String,
        path: String,
        #[source]
        source: reqwest::Error,
    },
}

impl Error {
    pub const fn status(&self) -> Option<u16> {
        match self {
            Self::Api { status, .. } => Some(*status),
            _ => None,
        }
    }

    pub const fn is_not_found(&self) -> bool {
        matches!(self.status(), Some(404))
    }

    /// A failure tied to one project (missing, no Maintainer role, or a
    /// rejected request) rather than to the connection or the credentials.
    pub const fn is_project_scoped(&self) -> bool {
        matches!(self.status(), Some(400 | 403 | 404 | 422))
    }

    /// A failure that may pass on its own: network, server error, or rate
    /// limit.
    pub const fn is_transient(&self) -> bool {
        match self {
            Self::Transport { .. } | Self::RateLimited { .. } => true,
            Self::Api { status, .. } => *status >= 500,
            _ => false,
        }
    }

    pub const fn retry_after(&self) -> Option<Duration> {
        match self {
            Self::RateLimited { retry_after, .. } => Some(*retry_after),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn api(status: u16) -> Error {
        Error::Api {
            method: "GET".into(),
            path: "/x".into(),
            status,
            message: "m".into(),
        }
    }

    #[test]
    fn classifies_statuses() {
        assert!(api(404).is_not_found());
        assert!(api(400).is_project_scoped());
        assert!(api(422).is_project_scoped());
        assert!(api(403).is_project_scoped());
        assert!(!api(401).is_project_scoped());
        assert!(api(502).is_transient());
        assert!(!api(401).is_transient());
        assert_eq!(api(500).retry_after(), None);
        let limited = Error::RateLimited {
            method: "GET".into(),
            path: "/x".into(),
            retry_after: Duration::from_secs(3),
        };
        assert!(limited.is_transient());
        assert_eq!(limited.retry_after(), Some(Duration::from_secs(3)));
        assert!(limited.to_string().contains("retry in 3s"));
    }
}
