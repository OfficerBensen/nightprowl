//! The project's GitHub repo: the update check, and the project pages the app opens (there
//! and on the website).
//!
//! The check is one anonymous GET for the public release list; nothing about the user, the
//! machine or the running version is sent. The answer is untrusted: only a strict `vX.Y.Z`
//! tag and the notes (shown as plain text) are taken from it, and every link is built here
//! from that version and the fixed repo address, never from a URL in the answer.

use std::fmt;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::error::{AppError, AppResult};
use crate::tls;

const REPO: &str = "OfficerBensen/nightprowl";
const WEBSITE: &str = "https://nightprowl.dev";
const API_HOST: &str = "api.github.com";
const TIMEOUT: Duration = Duration::from_secs(20);
/// Ten releases with their notes and asset lists are far below this.
const MAX_RESPONSE: usize = 2 * 1024 * 1024;
const MAX_NOTES_CHARS: usize = 20_000;

/// A semantic version. Only whether there is a pre-release part is kept: published
/// pre-releases are ignored, so it matters only for a pre-release build of the app itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Version {
    /// Major, minor, patch.
    core: [u64; 3],
    pre_release: bool,
}

impl Version {
    pub fn parse(s: &str) -> Option<Self> {
        let s = s.split_once('+').map_or(s, |(v, _build)| v);
        let (core, pre) = match s.split_once('-') {
            Some((core, pre)) => (core, Some(pre)),
            None => (s, None),
        };
        if pre.is_some_and(str::is_empty) {
            return None;
        }
        let mut parts = core.split('.');
        let core = [
            number(parts.next()?)?,
            number(parts.next()?)?,
            number(parts.next()?)?,
        ];
        parts.next().is_none().then_some(Self {
            core,
            pre_release: pre.is_some(),
        })
    }

    /// A plain `X.Y.Z`: no pre-release part and no build metadata.
    fn parse_stable(s: &str) -> Option<Self> {
        Self::parse(s).filter(|v| !v.pre_release && !s.contains('+'))
    }

    /// True if this release should be offered to someone running `current`. A pre-release
    /// comes before the release with the same number.
    fn is_newer_than(&self, current: &Self) -> bool {
        (self.core, !self.pre_release) > (current.core, !current.pre_release)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [major, minor, patch] = self.core;
        write!(f, "{major}.{minor}.{patch}")
    }
}

/// Digits only, no leading zeros (semver 2.0.0, item 2).
fn number(s: &str) -> Option<u64> {
    let ok = !s.is_empty()
        && s.bytes().all(|b| b.is_ascii_digit())
        && (s.len() == 1 || !s.starts_with('0'));
    if ok { s.parse().ok() } else { None }
}

#[derive(Debug, Deserialize)]
struct ApiRelease {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    body: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
struct Release {
    version: Version,
    notes: String,
}

/// Serialized as `{ status, ... }`.
#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum UpdateCheck {
    UpToDate,
    Available { version: String, notes: String },
}

/// The newest stable release in GitHub's release list, or None if there is none.
fn newest_release(json: &[u8]) -> AppResult<Option<Release>> {
    let releases: Vec<ApiRelease> = serde_json::from_slice(json)
        .map_err(|_| AppError::UpdateCheck("GitHub's answer could not be read".into()))?;
    Ok(releases
        .into_iter()
        .filter(|r| !r.draft && !r.prerelease)
        .filter_map(|r| {
            let version = Version::parse_stable(r.tag_name.strip_prefix('v')?)?;
            Some(Release {
                version,
                notes: clean_notes(r.body.as_deref().unwrap_or_default()),
            })
        })
        .max_by_key(|r| r.version.core))
}

/// Release notes as bounded plain text, without control or text-direction characters.
fn clean_notes(body: &str) -> String {
    let text: String = body
        .chars()
        .filter(|c| {
            matches!(c, '\n' | '\t')
                || !(c.is_control()
                    || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        })
        .take(MAX_NOTES_CHARS)
        .collect();
    text.trim().to_owned()
}

fn compare(newest: Option<Release>, current: &str) -> AppResult<UpdateCheck> {
    let current = Version::parse(current)
        .ok_or_else(|| AppError::Internal("the app's own version is malformed".into()))?;
    let newest = newest
        .ok_or_else(|| AppError::UpdateCheck("no releases have been published yet".into()))?;
    Ok(if newest.version.is_newer_than(&current) {
        UpdateCheck::Available {
            version: newest.version.to_string(),
            notes: newest.notes,
        }
    } else {
        UpdateCheck::UpToDate
    })
}

/// Asks GitHub for the newest release and compares it with the running version.
pub async fn check_for_updates() -> AppResult<UpdateCheck> {
    let response = tokio::time::timeout(TIMEOUT, fetch_releases())
        .await
        .map_err(|_| AppError::UpdateCheck("GitHub did not answer in time".into()))??;
    let newest = newest_release(&response.into_body()?)?;
    compare(newest, env!("CARGO_PKG_VERSION"))
}

async fn fetch_releases() -> AppResult<Response> {
    let failed = |e: std::io::Error| {
        AppError::UpdateCheck(format!(
            "could not reach GitHub; check your internet connection ({e})"
        ))
    };
    let tcp = TcpStream::connect((API_HOST, 443)).await.map_err(failed)?;
    let mut stream = tls::connect_trusted(tcp, API_HOST).await.map_err(failed)?;
    // GitHub refuses requests without a User-Agent; this one names the app, not its version.
    let request = format!(
        "GET /repos/{REPO}/releases?per_page=10 HTTP/1.1\r\n\
         Host: {API_HOST}\r\n\
         User-Agent: Nightprowl\r\n\
         Accept: application/vnd.github+json\r\n\
         Accept-Encoding: identity\r\n\
         Connection: close\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).await.map_err(failed)?;
    stream.flush().await.map_err(failed)?;
    let raw = read_all(&mut stream).await.map_err(failed)?;
    Response::parse(&raw)
        .ok_or_else(|| AppError::UpdateCheck("GitHub's answer could not be read".into()))
}

/// Reads until the server closes the connection. A close without TLS close_notify is fine:
/// `Response::parse` checks that the body is complete.
async fn read_all(stream: &mut (impl AsyncRead + Unpin)) -> std::io::Result<Vec<u8>> {
    let mut raw = Vec::new();
    let mut limited = stream.take(MAX_RESPONSE as u64 + 1);
    match limited.read_to_end(&mut raw).await {
        Err(e) if e.kind() != std::io::ErrorKind::UnexpectedEof => return Err(e),
        _ => {}
    }
    if raw.len() > MAX_RESPONSE {
        return Err(std::io::Error::other("the answer is too large"));
    }
    Ok(raw)
}

/// Just enough of an HTTP/1.1 response for one GET with `Connection: close`.
#[derive(Debug)]
struct Response {
    status: u16,
    rate_limited: bool,
    body: Vec<u8>,
}

impl Response {
    fn parse(raw: &[u8]) -> Option<Self> {
        let split = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
        let head = std::str::from_utf8(raw.get(..split)?).ok()?;
        let rest = raw.get(split + 4..)?;

        let mut lines = head.split("\r\n");
        let status_line = lines.next()?.strip_prefix("HTTP/1.")?;
        let status = status_line.split(' ').nth(1)?.parse().ok()?;
        let headers: Vec<(&str, &str)> = lines
            .filter_map(|l| l.split_once(':'))
            .map(|(k, v)| (k, v.trim()))
            .collect();
        let header = |name: &str| {
            headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(name))
                .map(|(_, v)| *v)
        };

        let body = match header("transfer-encoding") {
            Some(e) if e.eq_ignore_ascii_case("chunked") => dechunk(rest)?,
            Some(_) => return None,
            None => {
                let len = header("content-length")?.parse().ok()?;
                rest.get(..len)?.to_vec()
            }
        };
        let rate_limited = status == 429
            || (status == 403
                && (header("x-ratelimit-remaining") == Some("0")
                    || header("retry-after").is_some()));
        Some(Self {
            status,
            rate_limited,
            body,
        })
    }

    fn into_body(self) -> AppResult<Vec<u8>> {
        let message = match self.status {
            200 => return Ok(self.body),
            _ if self.rate_limited => {
                "GitHub is limiting requests from your network; try again in an hour".into()
            }
            // GitHub answers 404, not 403, for a private repo.
            404 => "the project's releases are not public on GitHub".into(),
            s => format!("GitHub answered with status {s}"),
        };
        Err(AppError::UpdateCheck(message))
    }
}

/// Decodes a chunked body; None if it is malformed or cut short.
fn dechunk(mut rest: &[u8]) -> Option<Vec<u8>> {
    let mut body = Vec::new();
    loop {
        let eol = rest.windows(2).position(|w| w == b"\r\n")?;
        let line = std::str::from_utf8(rest.get(..eol)?).ok()?;
        let size = line.split(';').next()?.trim();
        let size = usize::from_str_radix(size, 16).ok()?;
        rest = rest.get(eol + 2..)?;
        if size == 0 {
            return Some(body);
        }
        body.extend_from_slice(rest.get(..size)?);
        rest = rest.get(size..)?.strip_prefix(b"\r\n")?;
    }
}

/// What a new issue starts with. The dialog shows exactly this before the browser opens.
#[derive(Debug, Serialize)]
pub struct IssueReport {
    title: &'static str,
    body: String,
}

/// Holds only the app version, the OS and the CPU type. Never add connection details,
/// host or user names, session output or logs: issues can be public.
pub fn issue_report() -> IssueReport {
    let os = match std::env::consts::OS {
        "windows" => "Windows",
        "macos" => "macOS",
        "linux" => "Linux",
        other => other,
    };
    IssueReport {
        title: "Problem: ",
        body: format!(
            "**What happened**\n\n\n\
             **What you expected**\n\n\n\
             **Steps to reproduce**\n1. \n\n\
             **Setup**\n\
             - Nightprowl {}\n\
             - {os} ({})\n",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::ARCH,
        ),
    }
}

/// The only project pages the app opens: its website, and pages of the repo.
#[derive(Debug, Deserialize)]
#[serde(tag = "page", rename_all = "snake_case")]
pub enum ProjectPage {
    Website,
    NewIssue,
    Releases,
    Release { version: String },
}

impl ProjectPage {
    pub fn url(&self) -> AppResult<String> {
        let base = format!("https://github.com/{REPO}");
        Ok(match self {
            Self::Website => WEBSITE.to_owned(),
            Self::NewIssue => {
                let report = issue_report();
                format!(
                    "{base}/issues/new?title={}&body={}",
                    encode(report.title),
                    encode(&report.body)
                )
            }
            Self::Releases => format!("{base}/releases"),
            Self::Release { version } => {
                let version = Version::parse_stable(version)
                    .ok_or_else(|| AppError::InvalidInput("not a release version".into()))?;
                format!("{base}/releases/tag/v{version}")
            }
        })
    }
}

/// Percent-encodes everything but RFC 3986 unreserved characters.
fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }

    fn release(tag: &str, draft: bool, prerelease: bool) -> serde_json::Value {
        serde_json::json!({
            "tag_name": tag, "draft": draft, "prerelease": prerelease,
            "body": format!("Notes for {tag}"),
            "html_url": "https://evil.example/",
        })
    }

    fn newest(releases: &[serde_json::Value]) -> Option<Release> {
        newest_release(&serde_json::to_vec(releases).unwrap()).unwrap()
    }

    #[test]
    fn versions_compare_as_numbers() {
        assert!(v("0.10.0").is_newer_than(&v("0.9.9")));
        assert!(v("1.0.0").is_newer_than(&v("0.99.99")));
        assert!(v("0.3.1").is_newer_than(&v("0.3.0")));
        assert!(!v("0.3.0").is_newer_than(&v("0.3.0")));
        assert!(!v("0.2.9").is_newer_than(&v("0.3.0")));
        // A release follows its own pre-releases; build metadata does not count.
        assert!(v("0.4.0").is_newer_than(&v("0.4.0-beta.1")));
        assert!(!v("0.3.9").is_newer_than(&v("0.4.0-beta.1")));
        assert!(!v("0.4.0").is_newer_than(&v("0.4.0+local")));
    }

    #[test]
    fn malformed_versions_are_refused() {
        for s in [
            "",
            "1",
            "1.2",
            "1.2.3.4",
            "01.2.3",
            "1.2.x",
            "1.2.-3",
            "+1.2.3",
            " 1.2.3",
            "1.2.3-",
            "v1.2.3",
            "1.2.99999999999999999999",
        ] {
            assert_eq!(Version::parse(s), None, "{s}");
        }
        assert!(Version::parse_stable("1.2.3-rc.1").is_none());
        assert!(Version::parse_stable("1.2.3+x").is_none());
    }

    #[test]
    fn newest_release_skips_drafts_prereleases_and_odd_tags() {
        let found = newest(&[
            release("v0.9.0", true, false),
            release("v0.8.0", false, true),
            release("v0.7.0-rc.1", false, false),
            release("nightly", false, false),
            release("v0.6.0/../../../evil", false, false),
            release("v0.3.2", false, false),
            release("v0.4.0", false, false),
        ])
        .unwrap();
        assert_eq!(found.version, v("0.4.0"));
        assert_eq!(found.notes, "Notes for v0.4.0");
        assert_eq!(newest(&[]), None);
        assert!(newest_release(b"{\"message\":\"x\"}").is_err());
    }

    #[test]
    fn missing_notes_are_empty_and_long_ones_are_cut() {
        let json = br#"[{"tag_name":"v1.0.0","draft":false,"prerelease":false,"body":null}]"#;
        assert_eq!(newest_release(json).unwrap().unwrap().notes, "");
        assert_eq!(clean_notes("a\r\n\u{1b}[31mb\u{202e}c\n"), "a\n[31mbc");
        assert_eq!(
            clean_notes(&"x".repeat(MAX_NOTES_CHARS + 5)).len(),
            MAX_NOTES_CHARS
        );
    }

    #[test]
    fn compares_with_the_running_version() {
        let found = || newest(&[release("v0.4.0", false, false)]);
        assert_eq!(
            compare(found(), "0.3.0").unwrap(),
            UpdateCheck::Available {
                version: "0.4.0".into(),
                notes: "Notes for v0.4.0".into()
            }
        );
        assert_eq!(compare(found(), "0.4.0").unwrap(), UpdateCheck::UpToDate);
        assert_eq!(compare(found(), "0.5.0").unwrap(), UpdateCheck::UpToDate);
        assert!(compare(None, "0.3.0").is_err());
    }

    #[test]
    fn reads_plain_and_chunked_responses() {
        let r = Response::parse(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\n[]").unwrap();
        assert_eq!(r.into_body().unwrap(), b"[]");
        let head = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n";
        let parse = |body: &str| Response::parse(format!("{head}{body}").as_bytes());
        let r = parse("3\r\nabc\r\nA;x=y\r\n0123456789\r\n0\r\n\r\n").unwrap();
        assert_eq!(r.into_body().unwrap(), b"abc0123456789");
        // Cut short or malformed.
        assert!(parse("3\r\nabc\r\n").is_none());
        assert!(parse("5\r\nabc").is_none());
        assert!(parse("ffffffffffffffff\r\nabc").is_none());
        assert!(Response::parse(b"HTTP/1.1 200 OK\r\ncontent-length: 9\r\n\r\n[]").is_none());
        assert!(Response::parse(b"HTTP/1.1 200 OK\r\n\r\n[]").is_none());
        assert!(Response::parse(b"").is_none());
    }

    #[test]
    fn failed_checks_say_why() {
        let message = |head: &str| {
            let raw = format!("HTTP/1.1 {head}\r\ncontent-length: 0\r\n\r\n");
            Response::parse(raw.as_bytes())
                .unwrap()
                .into_body()
                .unwrap_err()
                .to_string()
        };
        assert!(message("403 Forbidden\r\nX-RateLimit-Remaining: 0").contains("limiting"));
        assert!(message("429 Too Many Requests").contains("limiting"));
        assert!(message("403 Forbidden\r\nx-ratelimit-remaining: 5").contains("status 403"));
        assert!(message("404 Not Found").contains("not public"));
        assert!(message("301 Moved Permanently").contains("status 301"));
    }

    #[test]
    fn issue_url_holds_the_encoded_report_and_nothing_else() {
        let url = ProjectPage::NewIssue.url().unwrap();
        let query = url
            .strip_prefix("https://github.com/OfficerBensen/nightprowl/issues/new?")
            .unwrap();
        let (title, body) = query.split_once("&body=").unwrap();
        assert_eq!(title, "title=Problem%3A%20");
        assert!(body.contains(&format!("Nightprowl%20{}", env!("CARGO_PKG_VERSION"))));
        assert!(body.contains("%0A1.%20%0A"));
        assert!(!body.contains(['&', '#', ' ', '\n', '+']));
        assert_eq!(encode("a&b=ü/+"), "a%26b%3D%C3%BC%2F%2B");
    }

    #[test]
    fn website_link_is_the_project_site() {
        let page: ProjectPage = serde_json::from_str(r#"{"page":"website"}"#).unwrap();
        assert_eq!(page.url().unwrap(), "https://nightprowl.dev");
    }

    #[test]
    fn release_links_stay_on_the_repo() {
        let url = |version: &str| {
            ProjectPage::Release {
                version: version.into(),
            }
            .url()
        };
        assert_eq!(
            url("0.4.0").unwrap(),
            "https://github.com/OfficerBensen/nightprowl/releases/tag/v0.4.0"
        );
        assert!(url("0.4.0/../../x").is_err());
        assert!(url("https://evil.example").is_err());
    }

    /// Talks to GitHub: `cargo test live_check -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore = "needs the internet"]
    async fn live_check() {
        let response = fetch_releases().await.unwrap();
        assert!(
            matches!(response.status, 200 | 404) || response.rate_limited,
            "status {}",
            response.status
        );
    }
}
