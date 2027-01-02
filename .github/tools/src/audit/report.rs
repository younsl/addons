//! Parses audit reports. `None` means the tool did not produce one, which is never a pass.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::Deserialize;

#[derive(Deserialize)]
struct CargoReport {
    vulnerabilities: CargoVulnerabilities,
    #[serde(default)]
    warnings: BTreeMap<String, Vec<CargoFinding>>,
}

#[derive(Deserialize)]
struct CargoVulnerabilities {
    list: Vec<CargoFinding>,
}

#[derive(Deserialize)]
struct CargoFinding {
    kind: Option<String>,
    advisory: Option<Advisory>,
    package: Package,
    versions: Option<Versions>,
}

#[derive(Deserialize)]
struct Advisory {
    id: String,
    title: String,
}

#[derive(Deserialize)]
struct Package {
    name: String,
    version: String,
}

#[derive(Deserialize)]
struct Versions {
    patched: Vec<String>,
}

#[derive(Deserialize)]
struct NpmReport {
    vulnerabilities: HashMap<String, NpmPackage>,
}

#[derive(Deserialize)]
struct NpmPackage {
    via: Vec<Via>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Via {
    Advisory {
        url: String,
        name: String,
        severity: String,
        title: String,
    },
    /// Another vulnerable package, listed on its own.
    Package(#[allow(dead_code)] String),
}

/// Vulnerabilities, plus any other advisory a patched release fixes.
/// Unmaintained and yanked notices have no patch and stay out.
pub fn cargo(json: &str) -> Option<Vec<String>> {
    let report: CargoReport = serde_json::from_str(json).ok()?;
    let vulnerabilities = report
        .vulnerabilities
        .list
        .iter()
        .map(|finding| finding.describe("vulnerability"));
    let fixable = report
        .warnings
        .values()
        .flatten()
        .filter(|finding| finding.advisory.is_some() && !finding.patched().is_empty())
        .map(|finding| finding.describe(finding.kind.as_deref().unwrap_or("warning")));
    Some(vulnerabilities.chain(fixable).collect())
}

pub fn npm(json: &str, ignored: &HashSet<String>) -> Option<Vec<String>> {
    let report: NpmReport = serde_json::from_str(json).ok()?;
    let findings: BTreeMap<String, String> = report
        .vulnerabilities
        .values()
        .flat_map(|package| &package.via)
        .filter_map(|via| match via {
            Via::Advisory {
                url,
                name,
                severity,
                title,
            } => {
                let id = url.rsplit('/').next().unwrap_or(url);
                Some((id.to_owned(), format!("{id} {name} ({severity}): {title}")))
            }
            Via::Package(_) => None,
        })
        .filter(|(id, _)| !ignored.contains(id))
        .collect();
    Some(findings.into_values().collect())
}

impl CargoFinding {
    fn patched(&self) -> &[String] {
        self.versions
            .as_ref()
            .map_or(&[], |versions| &versions.patched)
    }

    fn describe(&self, kind: &str) -> String {
        let (id, title) = self
            .advisory
            .as_ref()
            .map_or(("unknown", ""), |a| (a.id.as_str(), a.title.as_str()));
        let patched = match self.patched() {
            [] => "none".to_owned(),
            versions => versions.join(" or "),
        };
        let Package { name, version } = &self.package;
        format!("{id} {name} {version} ({kind}, patched {patched}): {title}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cargo_reports_vulnerabilities_and_fixable_warnings() {
        let json = r#"{
          "vulnerabilities": {"found": true, "count": 1, "list": [
            {"advisory": {"id": "RUSTSEC-1", "title": "bad"}, "package": {"name": "a", "version": "1.0.0"}, "versions": {"patched": [">=1.1", ">=2"], "unaffected": []}},
            {"advisory": {"id": "RUSTSEC-2", "title": "worse"}, "package": {"name": "b", "version": "1.0.0"}, "versions": {"patched": []}}
          ]},
          "warnings": {
            "unsound": [{"kind": "unsound", "advisory": {"id": "RUSTSEC-3", "title": "ub"}, "package": {"name": "c", "version": "1.0.0"}, "versions": {"patched": [">=3"]}}],
            "unmaintained": [{"kind": "unmaintained", "advisory": {"id": "RUSTSEC-4", "title": "old"}, "package": {"name": "d", "version": "1.0.0"}, "versions": {"patched": []}}],
            "yanked": [{"kind": "yanked", "advisory": null, "package": {"name": "e", "version": "1.0.0"}, "versions": null}]
          }
        }"#;
        assert_eq!(
            cargo(json).unwrap(),
            [
                "RUSTSEC-1 a 1.0.0 (vulnerability, patched >=1.1 or >=2): bad",
                "RUSTSEC-2 b 1.0.0 (vulnerability, patched none): worse",
                "RUSTSEC-3 c 1.0.0 (unsound, patched >=3): ub",
            ]
        );
    }

    #[test]
    fn npm_reports_each_advisory_once_unless_ignored() {
        let json = r#"{"vulnerabilities": {
          "x": {"via": [{"source": 1, "url": "https://github.com/advisories/GHSA-b", "name": "x", "severity": "high", "title": "t"}]},
          "y": {"via": ["x", {"url": "https://github.com/advisories/GHSA-b", "name": "x", "severity": "high", "title": "t"}]},
          "z": {"via": [{"url": "https://github.com/advisories/GHSA-a", "name": "z", "severity": "low", "title": "u"}]}
        }}"#;
        assert_eq!(
            npm(json, &HashSet::new()).unwrap(),
            ["GHSA-a z (low): u", "GHSA-b x (high): t"]
        );
        let ignored = HashSet::from(["GHSA-a".to_owned()]);
        assert_eq!(npm(json, &ignored).unwrap(), ["GHSA-b x (high): t"]);
    }

    #[test]
    fn missing_report_is_not_a_pass() {
        assert!(cargo("").is_none());
        assert!(cargo(r#"{"error": "x"}"#).is_none());
        let offline = r#"{"message": "ECONNREFUSED", "error": {}}"#;
        assert!(npm(offline, &HashSet::new()).is_none());
        let clean = npm(r#"{"vulnerabilities": {}}"#, &HashSet::new());
        assert_eq!(clean, Some(Vec::new()));
    }
}
