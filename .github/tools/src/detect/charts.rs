use std::fs;
use std::path::Path;

use serde::Serialize;

use super::{Context, Outputs, matrix};
use crate::error::{Error, Result};
use crate::git;

#[derive(Serialize)]
struct Release {
    chart_name: String,
    version: String,
    app_version: String,
    chart_path: String,
}

pub fn detect(context: &Context) -> Result<Outputs> {
    let mut releases = Vec::new();
    for path in candidates(context)? {
        let chart = read(context.root, path)?;
        if context.should_release(&format!("charts/{}", chart.chart_name), &chart.version)? {
            releases.push(chart);
        }
    }
    if releases.is_empty() {
        return Ok(vec![
            ("has_changes", "false".to_owned()),
            ("matrix", "{}".to_owned()),
        ]);
    }
    Ok(vec![
        ("has_changes", "true".to_owned()),
        ("matrix", matrix(&releases)?),
    ])
}

fn candidates(context: &Context) -> Result<Vec<String>> {
    let mut paths: Vec<String> = git::files(context.root, &[":(glob)box/**/Chart.yaml"])?
        .into_iter()
        .filter(|file| context.is_candidate(file))
        .filter_map(|file| file.strip_suffix("/Chart.yaml").map(str::to_owned))
        .collect();
    if let Some(name) = context.selected {
        paths.retain(|path| path.ends_with(&format!("/{name}")));
        paths.truncate(1);
    }
    context.require_match(!paths.is_empty())?;
    Ok(paths)
}

fn read(root: &Path, chart_path: String) -> Result<Release> {
    let file = format!("{chart_path}/Chart.yaml");
    let content = fs::read_to_string(root.join(&file)).map_err(Error::io(&file))?;
    let version = top_level(&content, "version").ok_or(Error::MissingField {
        field: "version",
        file,
    })?;
    Ok(Release {
        chart_name: chart_path.rsplit('/').next().unwrap_or_default().to_owned(),
        version,
        app_version: top_level(&content, "appVersion").unwrap_or_else(|| "N/A".to_owned()),
        chart_path,
    })
}

/// A scalar at the top level of a YAML document, without quotes or trailing comment.
fn top_level(content: &str, key: &str) -> Option<String> {
    content
        .lines()
        .find_map(|line| line.strip_prefix(key)?.strip_prefix(':'))
        .and_then(|value| value.split_whitespace().next())
        .map(|value| value.trim_matches(['"', '\'']).to_owned())
        .filter(|value| !value.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::tests::{Published, Unreachable, json, manual};
    use crate::git::tests::repository;
    use tempfile::TempDir;

    fn charts() -> TempDir {
        repository(&[
            (
                "box/addons/a/charts/a/Chart.yaml",
                "name: a\nversion: 1.0.0\nappVersion: \"2.0.0\"\ndependencies:\n  - name: x\n    version: 9.9.9\n",
            ),
            ("box/addons/charts/b/Chart.yaml", "version: 0.1.0 # note\n"),
        ])
    }

    #[test]
    fn manual_run_skips_published_versions() {
        let repo = charts();
        let registry = Published(&[("younsl/charts/b", "0.1.0")]);
        let outputs = detect(&manual(repo.path(), &registry)).unwrap();
        assert_eq!(outputs[0].1, "true");
        assert_eq!(
            outputs[1].1,
            r#"{"include":[{"chart_name":"a","version":"1.0.0","app_version":"2.0.0","chart_path":"box/addons/a/charts/a"}]}"#
        );
    }

    #[test]
    fn nothing_new_reports_no_changes() {
        let repo = charts();
        let registry = Published(&[("younsl/charts/a", "1.0.0"), ("younsl/charts/b", "0.1.0")]);
        let outputs = detect(&manual(repo.path(), &registry)).unwrap();
        assert_eq!(outputs[0].1, "false");
        assert_eq!(outputs[1].1, "{}");
    }

    #[test]
    fn push_releases_only_changed_charts() {
        let repo = charts();
        let registry = Published(&[]);
        let mut context = manual(repo.path(), &registry);
        context.changed = Some(vec![
            "box/addons/charts/b/Chart.yaml".to_owned(),
            "box/addons/a/charts/a/values.yaml".to_owned(),
            "box/addons/gone/Chart.yaml".to_owned(),
        ]);
        let include = &json(&detect(&context).unwrap(), "matrix")["include"];
        assert_eq!(include.as_array().unwrap().len(), 1);
        assert_eq!(include[0]["chart_name"], "b");
        assert_eq!(include[0]["app_version"], "N/A");
    }

    #[test]
    fn unknown_selection_and_failed_lookup_are_errors() {
        let repo = charts();
        let registry = Published(&[]);
        let mut context = manual(repo.path(), &registry);
        context.selected = Some("nope");
        assert!(matches!(
            detect(&context),
            Err(Error::UnknownSelection(name)) if name == "nope"
        ));
        assert!(detect(&manual(repo.path(), &Unreachable)).is_err());
    }

    #[test]
    fn chart_without_version_is_an_error() {
        let repo = repository(&[("box/a/Chart.yaml", "name: a\n")]);
        let registry = Published(&[]);
        let error = detect(&manual(repo.path(), &registry)).err().unwrap();
        assert_eq!(error.to_string(), "version not found in box/a/Chart.yaml");
    }
}
