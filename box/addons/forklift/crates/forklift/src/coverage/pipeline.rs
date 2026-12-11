//! Reads made for one project on demand rather than during the crawl: its CI
//! definitions and the tip commit behind its verdict.

use crate::coverage::evidence::{VENDOR_RE, body_matches, is_ci_file};
use crate::coverage::source::{RepoRef, SourceClient};
use crate::coverage::types::{LastCommit, Pipeline, PipelineFile};
use crate::coverage::views::parse_gitlab_time;
use crate::coverage::{Error, Res, Scanner};

/// pipelineFileMaxBytes caps one file in the pipeline viewer so a single huge
/// YAML cannot flood the console.
const PIPELINE_FILE_MAX_BYTES: usize = 128 << 10;
/// pipelineMaxFiles caps how many CI files one ref returns.
const PIPELINE_MAX_FILES: usize = 20;

impl Scanner {
    /// resolveProject finds a project's id and default branch, from the last
    /// scan when possible and from the Git host otherwise. The third result is
    /// the branch the verdict came from, empty when there is no scanned verdict.
    async fn resolve_project(
        &self,
        client: &SourceClient,
        project_path: &str,
    ) -> Res<(i64, String, String)> {
        if let Some(known) = self.project(project_path) {
            return Ok((known.id, known.default_branch, known.branch));
        }
        let raw = client.get_project(project_path).await?;
        Ok((raw.id, raw.default_branch, String::new()))
    }

    /// Pipeline returns the CI definitions of one ref for the pipeline viewer.
    ///
    /// Only paths matching the CI pattern are ever read. That allowlist is
    /// the whole security boundary of this call: it must never widen to arbitrary
    /// repository files, since the viewer exists to show how a project builds,
    /// not to expose its source.
    pub async fn pipeline(&self, project_path: &str, requested_ref: &str) -> Res<Pipeline> {
        if !self.enabled() {
            return Err(Error::Msg(
                "coverage scanning is not configured".to_string(),
            ));
        }
        let client = self.new_client();
        let (project_id, default_branch, verdict_branch) =
            self.resolve_project(&client, project_path).await?;

        // Default to the branch the wiring was found on, so the viewer shows the
        // pipeline the verdict was actually based on.
        let mut r#ref = requested_ref.to_string();
        if r#ref.is_empty() {
            r#ref = verdict_branch;
        }
        if r#ref.is_empty() {
            r#ref = default_branch;
        }
        if r#ref.is_empty() {
            r#ref = "HEAD".to_string();
        }

        let repo = RepoRef {
            id: project_id,
            path: project_path,
        };
        let tree = client.tree(repo, &r#ref).await?;

        let mut ci_paths: Vec<String> = tree
            .into_iter()
            .filter(|path| !VENDOR_RE.is_match(path) && is_ci_file(path))
            .collect();
        ci_paths.sort();
        if ci_paths.len() > PIPELINE_MAX_FILES {
            ci_paths.truncate(PIPELINE_MAX_FILES);
        }

        let host = self.match_host();
        let mut files: Vec<PipelineFile> = Vec::with_capacity(ci_paths.len());
        for file_path in &ci_paths {
            // Re-check the allowlist on the exact path about to be read.
            if !is_ci_file(file_path) {
                continue;
            }
            let body = match client.read_file(repo, file_path, &r#ref).await {
                Ok(body) => body,
                Err(e) if e.is_not_found() => continue,
                Err(e) => return Err(e),
            };
            let truncated = body.len() > PIPELINE_FILE_MAX_BYTES;
            let content = if truncated {
                truncate_at_char_boundary(&body, PIPELINE_FILE_MAX_BYTES).to_string()
            } else {
                body.clone()
            };
            files.push(PipelineFile {
                path: file_path.clone(),
                content,
                truncated,
                matches_forklift: body_matches(&host, file_path, &body),
            });
        }
        Ok(Pipeline {
            project_path: project_path.to_string(),
            ref_: r#ref,
            files,
        })
    }

    /// LastCommit returns the tip commit of the branch the verdict came from, or
    /// of the default branch. `None` when the project has no branch to read.
    pub async fn last_commit(&self, project_path: &str) -> Res<Option<LastCommit>> {
        if !self.enabled() {
            return Err(Error::Msg(
                "coverage scanning is not configured".to_string(),
            ));
        }
        let client = self.new_client();
        let (project_id, default_branch, verdict_branch) =
            self.resolve_project(&client, project_path).await?;
        let mut r#ref = verdict_branch;
        if r#ref.is_empty() {
            r#ref = default_branch;
        }
        if r#ref.is_empty() {
            return Ok(None);
        }

        let repo = RepoRef {
            id: project_id,
            path: project_path,
        };
        let c = match client.last_commit(repo, &r#ref).await {
            Ok(Some(c)) => c,
            Ok(None) => return Ok(None),
            Err(e) if e.is_not_found() => return Ok(None),
            Err(e) => return Err(e),
        };
        Ok(Some(LastCommit {
            ref_: r#ref,
            short_id: c.short_id,
            title: c.title,
            author_name: c.author_name,
            committed_at: parse_gitlab_time(&c.committed_date),
            web_url: c.web_url,
        }))
    }
}

fn truncate_at_char_boundary(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}
