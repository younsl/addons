use std::time::Duration;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("build the HTTP client: {0}")]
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

    #[error("{method} {path}: {source}")]
    Transport {
        method: String,
        path: String,
        #[source]
        source: reqwest::Error,
    },

    #[error("{method} {path} returned {status}: {message}")]
    Api {
        method: String,
        path: String,
        status: u16,
        message: String,
    },

    #[error("{method} {path} is rate limited, retry in {}s", retry_after.as_secs())]
    RateLimited {
        method: String,
        path: String,
        retry_after: Duration,
    },

    #[error("decode the {method} {path} response: {source}")]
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

    /// A failure tied to one login (unknown user, rejected membership) rather
    /// than to the connection or the credentials.
    pub const fn is_user_scoped(&self) -> bool {
        matches!(self.status(), Some(404 | 422))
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
    fn classifies_by_status() {
        assert!(api(404).is_not_found());
        assert!(api(404).is_user_scoped());
        assert!(api(422).is_user_scoped());
        assert!(!api(401).is_user_scoped());
        assert_eq!(api(500).status(), Some(500));
        assert_eq!(api(500).retry_after(), None);
        assert_eq!(api(422).to_string(), "GET /x returned 422: m");
        assert!(api(503).is_transient());
        assert!(!api(401).is_transient());
    }

    #[test]
    fn rate_limit_carries_its_delay() {
        let e = Error::RateLimited {
            method: "PUT".into(),
            path: "/y".into(),
            retry_after: Duration::from_secs(42),
        };
        assert_eq!(e.retry_after(), Some(Duration::from_secs(42)));
        assert_eq!(e.status(), None);
        assert!(e.is_transient());
        assert_eq!(e.to_string(), "PUT /y is rate limited, retry in 42s");
    }
}
