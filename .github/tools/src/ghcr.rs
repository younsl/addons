use std::process::Command;

use serde::Deserialize;

use crate::error::{Error, Result};
use crate::process;

pub trait Registry {
    fn has_tag(&self, image: &str, tag: &str) -> Result<bool>;
}

pub struct Ghcr<'a> {
    pub host: &'a str,
    pub actor: &'a str,
    pub token: &'a str,
}

#[derive(Deserialize)]
struct TokenResponse {
    #[serde(default)]
    token: String,
}

#[derive(Deserialize)]
struct TagList {
    tags: Option<Vec<String>>,
}

impl Registry for Ghcr<'_> {
    fn has_tag(&self, image: &str, tag: &str) -> Result<bool> {
        let host = self.host;
        let (_, body) = get(
            &format!("https://{host}/token?service={host}&scope=repository:{image}:pull"),
            &format!(
                "user = {}",
                quote(&format!("{}:{}", self.actor, self.token))
            ),
        )?;
        let bearer = pull_token(image, &body)?;
        let (status, body) = get(
            &format!("https://{host}/v2/{image}/tags/list"),
            &format!(
                "header = {}",
                quote(&format!("Authorization: Bearer {bearer}"))
            ),
        )?;
        listed(image, tag, &status, &body)
    }
}

/// Fetches a URL with curl and returns the HTTP status and the body.
fn get(url: &str, credential: &str) -> Result<(String, String)> {
    let response = process::stdout_with_input(
        Command::new("curl").args([
            "-sS",
            "--retry",
            "3",
            "--max-time",
            "30",
            "-w",
            "\n%{http_code}",
            "-K",
            "-",
            url,
        ]),
        credential,
    )?;
    let (body, status) = response.rsplit_once('\n').unwrap_or(("", &response));
    Ok((status.to_owned(), body.to_owned()))
}

fn quote(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

fn pull_token(image: &str, body: &str) -> Result<String> {
    serde_json::from_str::<TokenResponse>(body)
        .ok()
        .map(|response| response.token)
        .filter(|token| !token.is_empty())
        .ok_or_else(|| Error::TokenRefused(image.to_owned()))
}

/// An unreadable registry is an error, never "not published".
fn listed(image: &str, tag: &str, status: &str, body: &str) -> Result<bool> {
    match status {
        "200" => {
            let list: TagList = serde_json::from_str(body)
                .map_err(Error::json(format!("GHCR tag list of {image}")))?;
            Ok(list.tags.unwrap_or_default().iter().any(|t| t == tag))
        }
        "404" => Ok(false),
        _ => Err(Error::Lookup {
            image: image.to_owned(),
            status: status.to_owned(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tag_list_decides_by_exact_match() {
        let body = r#"{"name":"o/a","tags":["1.0.0","latest"]}"#;
        assert!(listed("o/a", "1.0.0", "200", body).unwrap());
        assert!(!listed("o/a", "1.0", "200", body).unwrap());
        assert!(!listed("o/a", "1.0.0", "200", r#"{"tags":null}"#).unwrap());
        assert!(!listed("o/a", "1.0.0", "404", "{}").unwrap());
    }

    #[test]
    fn unreadable_registry_is_an_error() {
        for status in ["000", "401", "429", "500"] {
            assert!(matches!(
                listed("o/a", "1", status, "{}"),
                Err(Error::Lookup { .. })
            ));
        }
        assert!(listed("o/a", "1", "200", "<html>").is_err());
    }

    #[test]
    fn empty_or_absent_token_is_refused() {
        assert_eq!(pull_token("o/a", r#"{"token":"t"}"#).unwrap(), "t");
        for body in ["", "{}", r#"{"token":""}"#, r#"{"errors":[]}"#] {
            assert!(matches!(
                pull_token("o/a", body),
                Err(Error::TokenRefused(_))
            ));
        }
    }

    #[test]
    fn unreachable_host_is_an_error() {
        let registry = Ghcr {
            host: "127.0.0.1:1",
            actor: "a",
            token: "b",
        };
        assert!(registry.has_tag("o/a", "1").is_err());
    }

    #[test]
    fn curl_config_values_are_escaped() {
        assert_eq!(quote(r#"a"b\c"#), r#""a\"b\\c""#);
    }
}
