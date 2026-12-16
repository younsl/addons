//! Git smart HTTP client that copies branches and tags from one server to
//! another without a working tree: protocol v2 `ls-refs` and `fetch` on the
//! source, `receive-pack` on the destination, and the pack streamed from one
//! to the other without being held in memory.

mod pkt;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::pin::Pin;
use std::time::Duration;

use bytes::{Bytes, BytesMut};
use futures::{Stream, StreamExt as _};
use reqwest::header::{ACCEPT, CONTENT_TYPE};
use reqwest::{Method, RequestBuilder, Response};

use pkt::Packet;

pub const ZERO_OID: &str = "0000000000000000000000000000000000000000";
pub const HEADS: &str = "refs/heads/";
const TAGS: &str = "refs/tags/";
const AGENT: &str = concat!("agent=ghes-site-admin-operator/", env!("CARGO_PKG_VERSION"));
/// Some Git hosts serve the smart protocol only to clients that identify as
/// Git, so the agent follows the `git/` prefix convention of libgit2 and
/// go-git.
const USER_AGENT: &str = concat!(
    "git/2.0 (ghes-site-admin-operator/",
    env!("CARGO_PKG_VERSION"),
    ")"
);
/// A large pushed pack is indexed and checked by hooks before GHES answers,
/// which takes far longer than an API call.
const READ_TIMEOUT: Duration = Duration::from_mins(5);
const MAX_REMOTE_ERRORS: usize = 5;

pub type PackStream = Pin<Box<dyn Stream<Item = Result<Bytes, Error>> + Send>>;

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

    #[error("{service} {repo}: {message}")]
    Transport {
        service: &'static str,
        repo: String,
        message: String,
    },

    #[error("{service} {repo} returned {status}")]
    Status {
        service: &'static str,
        repo: String,
        status: u16,
    },

    #[error("{service} {repo}: {message}")]
    Protocol {
        service: &'static str,
        repo: String,
        message: String,
    },

    #[error("{service} {repo}: the server answered {message}")]
    Remote {
        service: &'static str,
        repo: String,
        message: String,
    },
}

impl Error {
    pub const fn status(&self) -> Option<u16> {
        match self {
            Self::Status { status, .. } => Some(*status),
            _ => None,
        }
    }
}

/// What went wrong inside a response body, before the request is named.
#[derive(Debug, PartialEq, Eq)]
enum Fault {
    Protocol(String),
    Remote(String),
}

impl From<String> for Fault {
    fn from(message: String) -> Self {
        Self::Protocol(message)
    }
}

impl Fault {
    fn into_error(self, service: &'static str, repo: &str) -> Error {
        let repo = repo.to_string();
        match self {
            Self::Protocol(message) => Error::Protocol {
                service,
                repo,
                message,
            },
            Self::Remote(message) => Error::Remote {
                service,
                repo,
                message,
            },
        }
    }
}

/// The error with every source in its chain, since reqwest hides the cause
/// of a failed request, such as a broken pack stream, in its sources.
fn chain(e: &dyn std::error::Error) -> String {
    let mut out = e.to_string();
    let mut source = e.source();
    while let Some(s) = source {
        out.push_str(": ");
        out.push_str(&s.to_string());
        source = s.source();
    }
    out
}

fn transport(service: &'static str, repo: &str, e: &reqwest::Error) -> Error {
    Error::Transport {
        service,
        repo: repo.to_string(),
        message: chain(e),
    }
}

fn is_oid(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// A branch or tag whose name can go into a push command as is.
fn is_synced_ref(name: &str) -> bool {
    (name.starts_with(HEADS) || name.starts_with(TAGS))
        && !name.ends_with("^{}")
        && !name.bytes().any(|b| b <= b' ' || b == 0x7f)
}

fn data_lines(body: &[u8]) -> Result<Vec<String>, Fault> {
    let mut out = Vec::new();
    for p in pkt::parse(body)? {
        if let Packet::Data(d) = p {
            let line = pkt::text(&d);
            if let Some(message) = line.strip_prefix("ERR ") {
                return Err(Fault::Remote(message.to_string()));
            }
            out.push(line);
        }
    }
    Ok(out)
}

/// Branches and tags of a source repository.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SourceRefs {
    repo: String,
    endpoint: String,
    /// The branch `HEAD` points to, without `refs/heads/`.
    pub head: Option<String>,
    /// Ref name to object ID, tags unpeeled.
    pub refs: BTreeMap<String, String>,
}

/// Branches, tags, and capabilities a destination repository advertises.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Advertisement {
    repo: String,
    endpoint: String,
    pub refs: BTreeMap<String, String>,
    capabilities: Vec<String>,
}

impl Advertisement {
    pub fn has(&self, capability: &str) -> bool {
        self.capabilities.iter().any(|c| c == capability)
    }
}

/// One ref update: `old` is [`ZERO_OID`] for a new ref.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    pub old: String,
    pub new: String,
    pub name: String,
}

/// The destination's answer to a push.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PushReport {
    /// Refs the destination did not update, with its reason.
    pub rejected: Vec<(String, String)>,
    /// Error lines the destination's hooks printed.
    pub remote_errors: Vec<String>,
}

fn parse_v2_capabilities(body: &[u8]) -> Result<(), Fault> {
    let lines = data_lines(body)?;
    let mut lines = lines.iter().filter(|l| !l.starts_with("# service="));
    if lines.next().map(String::as_str) == Some("version 2") {
        Ok(())
    } else {
        Err(Fault::Protocol(
            "the server does not speak Git protocol v2".into(),
        ))
    }
}

fn parse_ls_refs(body: &[u8]) -> Result<(Option<String>, BTreeMap<String, String>), Fault> {
    let mut head = None;
    let mut refs = BTreeMap::new();
    for line in data_lines(body)? {
        let mut parts = line.split(' ');
        let (Some(oid), Some(name)) = (parts.next(), parts.next()) else {
            return Err(Fault::Protocol(format!("unexpected ls-refs line {line:?}")));
        };
        if name == "HEAD" {
            head = parts
                .find_map(|a| a.strip_prefix("symref-target:"))
                .and_then(|t| t.strip_prefix(HEADS))
                .map(str::to_string);
        } else if is_oid(oid) && is_synced_ref(name) {
            refs.insert(name.to_string(), oid.to_string());
        }
    }
    Ok((head, refs))
}

fn parse_advertisement(body: &[u8]) -> Result<(BTreeMap<String, String>, Vec<String>), Fault> {
    let mut refs = BTreeMap::new();
    let mut capabilities = None;
    for line in data_lines(body)? {
        if line.starts_with("# service=") {
            continue;
        }
        let refpart = match line.split_once('\0') {
            Some((r, caps)) => {
                capabilities.get_or_insert_with(|| {
                    caps.split(' ')
                        .filter(|c| !c.is_empty())
                        .map(str::to_string)
                        .collect()
                });
                r
            }
            None => line.as_str(),
        };
        let Some((oid, name)) = refpart.split_once(' ') else {
            return Err(Fault::Protocol(format!(
                "unexpected ref advertisement line {line:?}"
            )));
        };
        if is_oid(oid) && oid != ZERO_OID && is_synced_ref(name) {
            refs.insert(name.to_string(), oid.to_string());
        }
    }
    let capabilities = capabilities.ok_or_else(|| {
        Fault::Protocol("the server advertised no receive-pack capabilities".into())
    })?;
    Ok((refs, capabilities))
}

fn parse_report(body: &[u8], sideband: bool) -> Result<PushReport, Fault> {
    let mut report = PushReport::default();
    let status = if sideband {
        let mut status = Vec::new();
        for p in pkt::parse(body)? {
            let Packet::Data(d) = p else { continue };
            match d.first() {
                Some(1) => status.extend_from_slice(&d[1..]),
                Some(2) => {
                    for line in String::from_utf8_lossy(&d[1..]).lines() {
                        let line = line.trim();
                        if line.to_ascii_lowercase().contains("error")
                            && report.remote_errors.len() < MAX_REMOTE_ERRORS
                        {
                            report.remote_errors.push(line.to_string());
                        }
                    }
                }
                Some(3) => return Err(Fault::Remote(pkt::text(&d[1..]))),
                _ => return Err(Fault::Protocol("unknown side-band channel".into())),
            }
        }
        status
    } else {
        body.to_vec()
    };
    let mut unpack = None;
    for line in data_lines(&status)? {
        if let Some(result) = line.strip_prefix("unpack ") {
            unpack = Some(result.to_string());
        } else if let Some(rest) = line.strip_prefix("ng ") {
            let (name, reason) = rest.split_once(' ').unwrap_or((rest, "rejected"));
            report.rejected.push((name.to_string(), reason.to_string()));
        }
    }
    match unpack.as_deref() {
        Some("ok") => Ok(report),
        Some(e) => {
            let mut message = format!("unpack {e}");
            for r in &report.remote_errors {
                message.push_str(", ");
                message.push_str(r);
            }
            Err(Fault::Remote(message))
        }
        None => Err(Fault::Protocol("no push report in the response".into())),
    }
}

/// Reads the side-band pack out of a protocol v2 `fetch` response as it
/// arrives.
struct Demux {
    resp: Response,
    buf: BytesMut,
    in_pack: bool,
    repo: String,
}

impl Demux {
    fn fault(&self, f: Fault) -> Error {
        f.into_error("fetch", &self.repo)
    }

    async fn next(mut self) -> Result<Option<(Bytes, Self)>, Error> {
        loop {
            let packet = pkt::take(&mut self.buf).map_err(|m| self.fault(m.into()))?;
            match packet {
                Some(Packet::Data(d)) if self.in_pack => match d.first() {
                    Some(1) => return Ok(Some((d.slice(1..), self))),
                    Some(2) => {}
                    Some(3) => return Err(self.fault(Fault::Remote(pkt::text(&d[1..])))),
                    _ => {
                        return Err(self.fault(Fault::Protocol("unknown side-band channel".into())));
                    }
                },
                Some(Packet::Data(d)) => {
                    let line = pkt::text(&d);
                    if line == "packfile" {
                        self.in_pack = true;
                    } else if let Some(m) = line.strip_prefix("ERR ") {
                        return Err(self.fault(Fault::Remote(m.to_string())));
                    }
                }
                Some(Packet::Flush) if self.in_pack => return Ok(None),
                Some(_) => {}
                None => match self.resp.chunk().await {
                    Ok(Some(c)) => self.buf.extend_from_slice(&c),
                    Ok(None) => {
                        return Err(self.fault(Fault::Protocol(
                            "the response ended before the pack did".into(),
                        )));
                    }
                    Err(e) => return Err(transport("fetch", &self.repo, &e)),
                },
            }
        }
    }
}

pub struct Config {
    /// The server's web root, such as `https://github.com`.
    pub url: String,
    /// The Basic auth user. GitHub ignores it, GHES logs it.
    pub username: String,
    /// `None` connects anonymously.
    pub token: Option<String>,
    pub ca_file: Option<PathBuf>,
}

/// One Git server, addressed by repository path `owner/name`.
#[derive(Clone)]
pub struct Remote {
    http: reqwest::Client,
    base: String,
    auth: Option<(String, String)>,
}

impl std::fmt::Debug for Remote {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Remote")
            .field("base", &self.base)
            .field("authenticated", &self.auth.is_some())
            .finish_non_exhaustive()
    }
}

impl Remote {
    pub fn new(config: Config) -> Result<Self, Error> {
        let mut builder = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(READ_TIMEOUT)
            .user_agent(USER_AGENT);
        if let Some(path) = &config.ca_file {
            let display = path.display().to_string();
            let pem = std::fs::read(path).map_err(|source| Error::CaFile {
                path: display.clone(),
                source,
            })?;
            for cert in
                reqwest::Certificate::from_pem_bundle(&pem).map_err(|source| Error::CaParse {
                    path: display.clone(),
                    source,
                })?
            {
                builder = builder.add_root_certificate(cert);
            }
        }
        Ok(Self {
            http: builder.build().map_err(Error::Client)?,
            base: config.url.trim_end_matches('/').to_string(),
            auth: config.token.map(|t| (config.username, t)),
        })
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    fn request(&self, method: Method, url: &str) -> RequestBuilder {
        let req = self.http.request(method, url);
        match &self.auth {
            Some((user, token)) => req.basic_auth(user, Some(token)),
            None => req,
        }
    }

    /// `GET info/refs`. Returns the repository URL the server answered from,
    /// which differs after a redirect such as a renamed repository.
    async fn discover(
        &self,
        service: &'static str,
        repo: &str,
        rpc: &str,
        v2: bool,
    ) -> Result<(String, Bytes), Error> {
        let endpoint = format!("{}/{repo}.git", self.base);
        let mut req = self.request(
            Method::GET,
            &format!("{endpoint}/info/refs?service=git-{rpc}"),
        );
        if v2 {
            req = req.header("Git-Protocol", "version=2");
        }
        let resp = req.send().await.map_err(|e| transport(service, repo, &e))?;
        let status = resp.status();
        if !status.is_success() {
            return Err(Error::Status {
                service,
                repo: repo.to_string(),
                status: status.as_u16(),
            });
        }
        let endpoint = resp
            .url()
            .as_str()
            .split_once("/info/refs")
            .map_or(endpoint, |(e, _)| e.to_string());
        let body = resp
            .bytes()
            .await
            .map_err(|e| transport(service, repo, &e))?;
        Ok((endpoint, body))
    }

    async fn rpc(
        &self,
        service: &'static str,
        repo: &str,
        endpoint: &str,
        rpc: &str,
        body: reqwest::Body,
        v2: bool,
    ) -> Result<Response, Error> {
        let mut req = self
            .request(Method::POST, &format!("{endpoint}/git-{rpc}"))
            .header(CONTENT_TYPE, format!("application/x-git-{rpc}-request"))
            .header(ACCEPT, format!("application/x-git-{rpc}-result"))
            .body(body);
        if v2 {
            req = req.header("Git-Protocol", "version=2");
        }
        let resp = req.send().await.map_err(|e| transport(service, repo, &e))?;
        let status = resp.status();
        if status.is_success() {
            Ok(resp)
        } else {
            Err(Error::Status {
                service,
                repo: repo.to_string(),
                status: status.as_u16(),
            })
        }
    }

    /// The branches and tags of `repo`, and the branch `HEAD` points to.
    pub async fn ls_refs(&self, repo: &str) -> Result<SourceRefs, Error> {
        let (endpoint, caps) = self.discover("ls-refs", repo, "upload-pack", true).await?;
        parse_v2_capabilities(&caps).map_err(|f| f.into_error("ls-refs", repo))?;

        let mut body = Vec::new();
        pkt::line(&mut body, b"command=ls-refs\n");
        pkt::line(&mut body, format!("{AGENT}\n").as_bytes());
        pkt::delim(&mut body);
        pkt::line(&mut body, b"symrefs\n");
        for prefix in ["HEAD", HEADS, TAGS] {
            pkt::line(&mut body, format!("ref-prefix {prefix}\n").as_bytes());
        }
        pkt::flush(&mut body);
        let resp = self
            .rpc("ls-refs", repo, &endpoint, "upload-pack", body.into(), true)
            .await?;
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| transport("ls-refs", repo, &e))?;
        let (head, refs) = parse_ls_refs(&bytes).map_err(|f| f.into_error("ls-refs", repo))?;
        Ok(SourceRefs {
            repo: repo.to_string(),
            endpoint,
            head,
            refs,
        })
    }

    /// Streams a pack with every object reachable from `wants` and not from
    /// `haves`. The pack is never thin, so the destination needs no object
    /// it does not already hold. `haves` the source does not know are
    /// ignored.
    pub async fn fetch(
        &self,
        source: &SourceRefs,
        wants: &[&str],
        haves: &[&str],
        ofs_delta: bool,
    ) -> Result<PackStream, Error> {
        let mut body = Vec::new();
        pkt::line(&mut body, b"command=fetch\n");
        pkt::line(&mut body, format!("{AGENT}\n").as_bytes());
        pkt::delim(&mut body);
        if ofs_delta {
            pkt::line(&mut body, b"ofs-delta\n");
        }
        pkt::line(&mut body, b"no-progress\n");
        for w in wants {
            pkt::line(&mut body, format!("want {w}\n").as_bytes());
        }
        for h in haves {
            pkt::line(&mut body, format!("have {h}\n").as_bytes());
        }
        pkt::line(&mut body, b"done\n");
        pkt::flush(&mut body);
        let resp = self
            .rpc(
                "fetch",
                &source.repo,
                &source.endpoint,
                "upload-pack",
                body.into(),
                true,
            )
            .await?;
        let demux = Demux {
            resp,
            buf: BytesMut::new(),
            in_pack: false,
            repo: source.repo.clone(),
        };
        Ok(Box::pin(futures::stream::try_unfold(demux, Demux::next)))
    }

    /// The branches, tags, and push capabilities of `repo`.
    pub async fn receive_refs(&self, repo: &str) -> Result<Advertisement, Error> {
        let (endpoint, body) = self
            .discover("receive-pack", repo, "receive-pack", false)
            .await?;
        let (refs, capabilities) =
            parse_advertisement(&body).map_err(|f| f.into_error("receive-pack", repo))?;
        Ok(Advertisement {
            repo: repo.to_string(),
            endpoint,
            refs,
            capabilities,
        })
    }

    /// Sends `commands` and the pack in one request, and reads the
    /// destination's per-ref report. Updates are forced: `old` only has to
    /// match the advertised value.
    pub async fn push(
        &self,
        dest: &Advertisement,
        commands: &[Command],
        pack: PackStream,
    ) -> Result<PushReport, Error> {
        let sideband = dest.has("side-band-64k");
        let mut caps = vec!["report-status"];
        if sideband {
            caps.push("side-band-64k");
        }
        caps.push(AGENT);
        let mut head = Vec::new();
        for (i, c) in commands.iter().enumerate() {
            let mut l = format!("{} {} {}", c.old, c.new, c.name);
            if i == 0 {
                l.push('\0');
                l.push_str(&caps.join(" "));
            }
            l.push('\n');
            pkt::line(&mut head, l.as_bytes());
        }
        pkt::flush(&mut head);
        let body =
            futures::stream::once(async move { Ok::<_, Error>(Bytes::from(head)) }).chain(pack);
        let resp = self
            .rpc(
                "receive-pack",
                &dest.repo,
                &dest.endpoint,
                "receive-pack",
                reqwest::Body::wrap_stream(body),
                false,
            )
            .await?;
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| transport("receive-pack", &dest.repo, &e))?;
        parse_report(&bytes, sideband).map_err(|f| f.into_error("receive-pack", &dest.repo))
    }
}

#[cfg(test)]
pub mod testing {
    use super::pkt;

    /// A response body of data pkt-lines ending in a flush.
    pub fn lines(lines: &[&str]) -> Vec<u8> {
        let mut out = Vec::new();
        for l in lines {
            pkt::line(&mut out, l.as_bytes());
        }
        pkt::flush(&mut out);
        out
    }

    /// A protocol v2 capability advertisement.
    pub fn v2_capabilities() -> Vec<u8> {
        lines(&["version 2\n", "ls-refs=unborn\n", "fetch=shallow\n"])
    }

    /// A protocol v2 `fetch` response carrying `pack` on side-band 1.
    pub fn fetch_response(pack: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        pkt::line(&mut out, b"packfile\n");
        pkt::line(&mut out, b"\x02Enumerating objects: 3\n");
        for chunk in pack.chunks(7) {
            let mut d = vec![1u8];
            d.extend_from_slice(chunk);
            pkt::line(&mut out, &d);
        }
        pkt::flush(&mut out);
        out
    }

    /// A receive-pack advertisement of `refs`, or of an empty repository.
    pub fn advertisement(refs: &[(&str, &str)]) -> Vec<u8> {
        let caps = "report-status side-band-64k ofs-delta delete-refs";
        let mut out = Vec::new();
        pkt::line(&mut out, b"# service=git-receive-pack\n");
        pkt::flush(&mut out);
        if refs.is_empty() {
            pkt::line(
                &mut out,
                format!("{} capabilities^{{}}\0{caps}\n", super::ZERO_OID).as_bytes(),
            );
        }
        for (i, (name, oid)) in refs.iter().enumerate() {
            let line = if i == 0 {
                format!("{oid} {name}\0{caps}\n")
            } else {
                format!("{oid} {name}\n")
            };
            pkt::line(&mut out, line.as_bytes());
        }
        pkt::flush(&mut out);
        out
    }

    /// A side-band push report: `unpack ok`, then `ok` or `ng` per ref.
    pub fn report(results: &[(&str, Option<&str>)]) -> Vec<u8> {
        let mut status = Vec::new();
        pkt::line(&mut status, b"unpack ok\n");
        for (name, ng) in results {
            let line = ng.map_or_else(|| format!("ok {name}\n"), |r| format!("ng {name} {r}\n"));
            pkt::line(&mut status, line.as_bytes());
        }
        pkt::flush(&mut status);
        let mut out = Vec::new();
        let mut d = vec![1u8];
        d.extend_from_slice(&status);
        pkt::line(&mut out, &d);
        pkt::flush(&mut out);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{body_string_contains, header, method, path, query_param};
    use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

    const A: &str = "1111111111111111111111111111111111111111";
    const B: &str = "2222222222222222222222222222222222222222";
    const T: &str = "3333333333333333333333333333333333333333";

    fn remote(url: &str, token: Option<&str>) -> Remote {
        crate::install_crypto_provider();
        Remote::new(Config {
            url: url.to_string(),
            username: "bot".into(),
            token: token.map(str::to_string),
            ca_file: None,
        })
        .unwrap()
    }

    fn ok(body: Vec<u8>) -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_bytes(body)
    }

    #[test]
    fn oids_and_ref_names_are_checked() {
        assert!(is_oid(A));
        assert!(!is_oid("1111"));
        assert!(!is_oid(&A.to_uppercase().replace('1', "G")));
        assert!(is_synced_ref("refs/heads/main"));
        assert!(is_synced_ref("refs/tags/v1.0.0"));
        assert!(!is_synced_ref("refs/tags/v1^{}"));
        assert!(!is_synced_ref("refs/pull/1/head"));
        assert!(!is_synced_ref("refs/heads/a b"));
        assert!(!is_synced_ref("HEAD"));
    }

    #[test]
    fn ls_refs_keeps_branches_tags_and_head() {
        let body = testing::lines(&[
            &format!("{A} HEAD symref-target:refs/heads/main\n"),
            &format!("{A} refs/heads/main\n"),
            &format!("{T} refs/tags/v1\n"),
            &format!("{B} refs/pull/1/head\n"),
        ]);
        let (head, refs) = parse_ls_refs(&body).unwrap();
        assert_eq!(head.as_deref(), Some("main"));
        assert_eq!(
            refs.into_iter().collect::<Vec<_>>(),
            [
                ("refs/heads/main".to_string(), A.to_string()),
                ("refs/tags/v1".to_string(), T.to_string())
            ]
        );
        assert_eq!(
            parse_ls_refs(&testing::lines(&["ERR access denied\n"])).unwrap_err(),
            Fault::Remote("access denied".into())
        );
        assert!(parse_ls_refs(&testing::lines(&["garbage\n"])).is_err());
    }

    #[test]
    fn capabilities_need_protocol_v2() {
        parse_v2_capabilities(&testing::v2_capabilities()).unwrap();
        let mut with_service = testing::lines(&["# service=git-upload-pack\n"]);
        with_service.extend(testing::v2_capabilities());
        parse_v2_capabilities(&with_service).unwrap();
        let v0 = testing::lines(&[&format!("{A} HEAD\0multi_ack\n")]);
        assert!(parse_v2_capabilities(&v0).is_err());
    }

    #[test]
    fn advertisement_parses_refs_and_capabilities() {
        let (refs, caps) = parse_advertisement(&testing::advertisement(&[
            ("refs/heads/main", A),
            ("refs/tags/v1", T),
            ("refs/tags/v1^{}", B),
        ]))
        .unwrap();
        assert_eq!(refs.len(), 2);
        assert!(caps.iter().any(|c| c == "side-band-64k"));
        let (refs, caps) = parse_advertisement(&testing::advertisement(&[])).unwrap();
        assert!(refs.is_empty());
        assert!(caps.iter().any(|c| c == "report-status"));
        assert!(parse_advertisement(&testing::lines(&[])).is_err());
        assert!(parse_advertisement(&testing::lines(&["nospace\0caps\n"])).is_err());
    }

    #[test]
    fn report_reads_rejections_and_hook_errors() {
        let r = parse_report(
            &testing::report(&[
                ("refs/heads/main", None),
                ("refs/heads/locked", Some("protected branch hook declined")),
            ]),
            true,
        )
        .unwrap();
        assert_eq!(
            r.rejected,
            [(
                "refs/heads/locked".to_string(),
                "protected branch hook declined".to_string()
            )]
        );

        let mut body = Vec::new();
        pkt::line(&mut body, b"\x02remote: error: GH013: file too large\n");
        let mut status = Vec::new();
        pkt::line(&mut status, b"unpack index-pack abnormal exit\n");
        pkt::flush(&mut status);
        let mut d = vec![1u8];
        d.extend_from_slice(&status);
        pkt::line(&mut body, &d);
        pkt::flush(&mut body);
        let Fault::Remote(m) = parse_report(&body, true).unwrap_err() else {
            panic!("not a remote fault");
        };
        assert!(m.contains("abnormal exit"), "{m}");
        assert!(m.contains("GH013"), "{m}");

        let plain = testing::lines(&["unpack ok\n", "ok refs/heads/main\n"]);
        assert_eq!(parse_report(&plain, false).unwrap(), PushReport::default());
        assert!(parse_report(&testing::lines(&[]), false).is_err());
        let mut fatal = Vec::new();
        pkt::line(&mut fatal, b"\x03denied\n");
        assert_eq!(
            parse_report(&fatal, true).unwrap_err(),
            Fault::Remote("denied".into())
        );
    }

    #[tokio::test]
    async fn ls_refs_speaks_protocol_v2() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/actions/checkout.git/info/refs"))
            .and(query_param("service", "git-upload-pack"))
            .and(header("Git-Protocol", "version=2"))
            .respond_with(ok(testing::v2_capabilities()))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/actions/checkout.git/git-upload-pack"))
            .and(header("Git-Protocol", "version=2"))
            .and(header("authorization", "Basic Ym90OnMzY3JldA=="))
            .and(body_string_contains("command=ls-refs"))
            .and(body_string_contains("ref-prefix refs/tags/"))
            .respond_with(ok(testing::lines(&[
                &format!("{A} HEAD symref-target:refs/heads/main\n"),
                &format!("{A} refs/heads/main\n"),
            ])))
            .expect(1)
            .mount(&server)
            .await;

        let r = remote(&format!("{}/", server.uri()), Some("s3cret"));
        assert!(!format!("{r:?}").contains("s3cret"));
        let refs = r.ls_refs("actions/checkout").await.unwrap();
        assert_eq!(refs.head.as_deref(), Some("main"));
        assert_eq!(refs.refs.len(), 1);
        assert_eq!(
            refs.endpoint,
            format!("{}/actions/checkout.git", server.uri())
        );
    }

    #[tokio::test]
    async fn missing_repositories_report_their_status() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&server)
            .await;
        let r = remote(&server.uri(), None);
        let err = r.ls_refs("actions/gone").await.unwrap_err();
        assert_eq!(err.status(), Some(404));
        assert_eq!(err.to_string(), "ls-refs actions/gone returned 404");
        let err = r.receive_refs("acme/gone").await.unwrap_err();
        assert_eq!(err.status(), Some(404));
    }

    #[tokio::test]
    async fn unreachable_servers_are_transport_errors() {
        let r = remote("http://127.0.0.1:1", None);
        let err = r.ls_refs("actions/checkout").await.unwrap_err();
        assert!(matches!(err, Error::Transport { .. }), "{err:?}");
        assert_eq!(err.status(), None);
    }

    struct Echo;

    impl Respond for Echo {
        fn respond(&self, req: &Request) -> ResponseTemplate {
            let body = String::from_utf8_lossy(&req.body).to_string();
            let caps_ok = body.contains("\0report-status side-band-64k agent=");
            let pack_ok = body.ends_with("0000PACKDATA-0123456789");
            if caps_ok && pack_ok {
                ok(testing::report(&[
                    ("refs/heads/main", None),
                    ("refs/tags/v1", None),
                ]))
            } else {
                ResponseTemplate::new(400).set_body_string(body)
            }
        }
    }

    #[tokio::test]
    async fn streams_the_fetched_pack_into_the_push() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/actions/checkout.git/git-upload-pack"))
            .and(body_string_contains(format!("want {A}\n").as_str()))
            .and(body_string_contains(format!("have {B}\n").as_str()))
            .and(body_string_contains("ofs-delta\n"))
            .and(body_string_contains("done\n"))
            .respond_with(ok(testing::fetch_response(b"PACKDATA-0123456789")))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/acme/checkout.git/info/refs"))
            .and(query_param("service", "git-receive-pack"))
            .respond_with(ok(testing::advertisement(&[("refs/heads/old", B)])))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/acme/checkout.git/git-receive-pack"))
            .and(header(
                "content-type",
                "application/x-git-receive-pack-request",
            ))
            .respond_with(Echo)
            .expect(1)
            .mount(&server)
            .await;

        let r = remote(&server.uri(), Some("t"));
        let source = SourceRefs {
            repo: "actions/checkout".into(),
            endpoint: format!("{}/actions/checkout.git", server.uri()),
            ..SourceRefs::default()
        };
        let dest = r.receive_refs("acme/checkout").await.unwrap();
        assert!(dest.has("ofs-delta"));
        assert_eq!(dest.refs.get("refs/heads/old").map(String::as_str), Some(B));
        let pack = r.fetch(&source, &[A], &[B], true).await.unwrap();
        let commands = [
            Command {
                old: ZERO_OID.into(),
                new: A.into(),
                name: "refs/heads/main".into(),
            },
            Command {
                old: ZERO_OID.into(),
                new: T.into(),
                name: "refs/tags/v1".into(),
            },
        ];
        let report = r.push(&dest, &commands, pack).await.unwrap();
        assert_eq!(report, PushReport::default());
    }

    #[tokio::test]
    async fn fetch_errors_surface_in_the_stream() {
        let server = MockServer::start().await;
        let mut band3 = Vec::new();
        pkt::line(&mut band3, b"packfile\n");
        pkt::line(&mut band3, b"\x03upload-pack: not our ref\n");
        Mock::given(method("POST"))
            .and(path("/a/x.git/git-upload-pack"))
            .respond_with(ok(band3))
            .mount(&server)
            .await;
        let mut truncated = Vec::new();
        pkt::line(&mut truncated, b"packfile\n");
        pkt::line(&mut truncated, b"\x01PACK");
        Mock::given(method("POST"))
            .and(path("/a/y.git/git-upload-pack"))
            .respond_with(ok(truncated))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/a/z.git/git-upload-pack"))
            .respond_with(ok(testing::lines(&["ERR upload-pack: bad want\n"])))
            .mount(&server)
            .await;

        let r = remote(&server.uri(), None);
        let src = |name: &str| SourceRefs {
            repo: format!("a/{name}"),
            endpoint: format!("{}/a/{name}.git", server.uri()),
            ..SourceRefs::default()
        };
        let collect = |s: PackStream| async move {
            s.collect::<Vec<_>>()
                .await
                .into_iter()
                .collect::<Result<Vec<Bytes>, Error>>()
        };

        let err = collect(r.fetch(&src("x"), &[A], &[], false).await.unwrap())
            .await
            .unwrap_err();
        assert!(err.to_string().contains("not our ref"), "{err}");
        let err = collect(r.fetch(&src("y"), &[A], &[], false).await.unwrap())
            .await
            .unwrap_err();
        assert!(err.to_string().contains("ended before the pack"), "{err}");
        let err = collect(r.fetch(&src("z"), &[A], &[], false).await.unwrap())
            .await
            .unwrap_err();
        assert!(matches!(err, Error::Remote { .. }), "{err:?}");
    }

    #[tokio::test]
    async fn a_broken_pack_fails_the_push_with_its_cause() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ok(testing::report(&[])))
            .mount(&server)
            .await;
        let r = remote(&server.uri(), None);
        let dest = Advertisement {
            repo: "acme/x".into(),
            endpoint: format!("{}/acme/x.git", server.uri()),
            capabilities: vec!["report-status".into()],
            ..Advertisement::default()
        };
        let broken: PackStream = Box::pin(futures::stream::once(async {
            Err(Error::Protocol {
                service: "fetch",
                repo: "a/x".into(),
                message: "source went away".into(),
            })
        }));
        let commands = [Command {
            old: ZERO_OID.into(),
            new: A.into(),
            name: "refs/heads/main".into(),
        }];
        let err = r.push(&dest, &commands, broken).await.unwrap_err();
        assert!(err.to_string().contains("source went away"), "{err}");
    }
}
