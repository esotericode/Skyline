//! Explicit provider actions only. Ordinary collection scans never construct an HTTP client.
use crate::{
    VERSION,
    hash::Cancellation,
    model::{FileRecord, Verification},
    store::Store,
    view::format_utc,
};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Seek, Write},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use ureq::http::HeaderMap;

const REPO: &str = "https://github.com/UnluckyForSome/Fresh1G1R";
const LATEST: &str = "https://api.github.com/repos/UnluckyForSome/Fresh1G1R/releases/latest";
const ASSET: &str = "Fresh1G1R-Original-No-Intro.zip";
const MAX_DOWNLOAD: u64 = 256 * 1024 * 1024;
const LOOKUP: &str = "https://hasheous.org/api/v1/Lookup/ByHash/sha1/";
const GITHUB: &str = "GitHub";
const HASHEOUS: &str = "Hasheous";
pub const WEEK: u64 = 7 * 86400;

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DatabaseInfo {
    pub release: String,
    pub url: String,
    pub sha256: String,
    pub bytes: u64,
    pub installed: u64,
    pub checked: u64,
    pub catalogs: usize,
    pub entries: usize,
    pub(crate) etag: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Progress {
    Checking,
    Download(u64, u64),
    Index(usize, usize, String),
    Finishing,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}
#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    digest: Option<String>,
    browser_download_url: String,
}

struct Reply {
    status: u16,
    headers: HeaderMap,
    body: Box<dyn Read>,
}

trait Client {
    fn get(&self, url: &str, etag: Option<&str>) -> Result<Reply>;
}
struct Https(ureq::Agent);
impl Https {
    fn new(redirects: u32) -> Self {
        Self(
            ureq::Agent::config_builder()
                .https_only(true)
                .user_agent(format!(
                    "Skyline-ROM-Manager/{VERSION} (+https://github.com/esotericode/Skyline)"
                ))
                .http_status_as_error(false)
                .max_redirects(redirects)
                .timeout_global(Some(Duration::from_secs(600)))
                .timeout_connect(Some(Duration::from_secs(10)))
                .timeout_resolve(Some(Duration::from_secs(10)))
                .timeout_per_read(Some(Duration::from_secs(15)))
                .timeout_recv_response(Some(Duration::from_secs(20)))
                .build()
                .new_agent(),
        )
    }
}
impl Client for Https {
    fn get(&self, url: &str, etag: Option<&str>) -> Result<Reply> {
        let mut req = self.0.get(url);
        if let Some(etag) = etag {
            req = req.header("If-None-Match", etag);
        }
        // A URL may contain a hash or a signed release redirect. Keep it out of errors.
        let response = req.call().map_err(|e| {
            let explanation = match e {
            ureq::Error::Timeout(_) => "The request timed out. Check your connection and try again.",
            ureq::Error::HostNotFound => "The provider could not be reached. Check your internet connection.",
            _ => "Could not establish a secure connection to the provider. Check your network and system clock.",
            };
            anyhow::anyhow!(explanation)
        })?;
        let (parts, body) = response.into_parts();
        Ok(Reply {
            status: parts.status.as_u16(),
            headers: parts.headers,
            body: Box::new(body.into_reader()),
        })
    }
}

fn header<'a>(headers: &'a HeaderMap, key: &str) -> Option<&'a str> {
    headers.get(key)?.to_str().ok()
}

fn retry_time(headers: &HeaderMap, at: u64) -> u64 {
    let retry = header(headers, "retry-after").and_then(|value| {
        value
            .parse::<u64>()
            .map(|seconds| at.saturating_add(seconds))
            .ok()
            .or_else(|| {
                Some(
                    httpdate::parse_http_date(value)
                        .ok()?
                        .duration_since(UNIX_EPOCH)
                        .ok()?
                        .as_secs(),
                )
            })
    });
    let reset = if header(headers, "x-ratelimit-remaining") == Some("0") {
        header(headers, "x-ratelimit-reset").and_then(|v| v.parse::<u64>().ok())
    } else {
        None
    };
    retry
        .into_iter()
        .chain(reset)
        .max()
        .unwrap_or(at + 60)
        .max(at + 1)
        .min(i64::MAX as u64)
}

fn request(
    store: &Store,
    client: &impl Client,
    provider: &str,
    url: &str,
    etag: Option<&str>,
    cancel: &Cancellation,
) -> Result<Reply> {
    cancel.check()?;
    let until = store.provider_pause(provider)?;
    ensure!(
        until <= now(),
        "{provider} requests paused until {}.",
        format_utc(until)
    );
    let reply = client
        .get(url, etag)
        .with_context(|| format!("Contacting {provider}"))?;
    cancel.check()?;
    if matches!(reply.status, 403 | 429)
        || (reply.status >= 400 && reply.headers.contains_key("retry-after"))
    {
        let until = retry_time(&reply.headers, now());
        store.pause_provider(provider, until)?;
        bail!(
            "{provider} declined the request (HTTP {}). Try again after {}.",
            reply.status,
            format_utc(until)
        );
    }
    Ok(reply)
}

fn json<T: serde::de::DeserializeOwned>(reply: Reply) -> Result<T> {
    const LIMIT: u64 = 1024 * 1024;
    let mut bytes = Vec::new();
    reply.body.take(LIMIT + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= LIMIT,
        "Provider response is too large"
    );
    serde_json::from_slice(&bytes).context("Unexpected provider response")
}

/// Download to an anonymous temporary file. No archive or extracted files are
/// placed in the user's DAT folder, ROM collection or application directory.
pub fn update_database(
    store: &mut Store,
    cancel: &Cancellation,
    progress: impl FnMut(Progress),
) -> Result<DatabaseInfo> {
    update(store, &Https::new(4), cancel, progress)
}

fn update(
    store: &mut Store,
    client: &impl Client,
    cancel: &Cancellation,
    mut progress: impl FnMut(Progress),
) -> Result<DatabaseInfo> {
    progress(Progress::Checking);
    let previous = store.database_info()?;
    let old_tag = previous.as_ref().and_then(|info| info.etag.as_deref());
    let reply = request(store, client, GITHUB, LATEST, old_tag, cancel)?;
    if reply.status == 304 && old_tag.is_some() {
        return store.mark_checked(previous.context("Missing previous database")?, now());
    }
    ensure!(
        reply.status == 200,
        "GitHub release check failed (HTTP {})",
        reply.status
    );
    let etag = header(&reply.headers, "etag")
        .filter(|s| s.len() <= 512)
        .map(String::from);
    let release: Release = json(reply)?;
    let asset = release
        .assets
        .into_iter()
        .find(|a| a.name == ASSET)
        .context("Original No-Intro release is missing")?;
    let tag = release.tag_name;
    ensure!(
        !tag.is_empty()
            && tag.len() <= 128
            && tag
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
            && !matches!(tag.as_str(), "." | ".."),
        "Invalid GitHub release tag"
    );
    let url = format!("{REPO}/releases/download/{tag}/{ASSET}");
    ensure!(
        asset.browser_download_url == url && (1..=MAX_DOWNLOAD).contains(&asset.size),
        "Unexpected No-Intro archive URL or size"
    );
    let digest = asset
        .digest
        .as_deref()
        .and_then(|s| s.strip_prefix("sha256:"))
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .context("Missing or invalid GitHub SHA-256")?
        .to_ascii_lowercase();
    if let Some(mut info) = previous.clone()
        && info.sha256 == digest
        && info.bytes == asset.size
    {
        info.etag = etag;
        return store.mark_checked(info, now());
    }
    let mut reply = request(store, client, GITHUB, &url, None, cancel)?;
    ensure!(
        reply.status == 200,
        "No-Intro download failed (HTTP {})",
        reply.status
    );
    let mut file = tempfile::tempfile().context("Creating temporary download")?;
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    let mut bytes = 0;
    progress(Progress::Download(0, asset.size));
    loop {
        cancel.check()?;
        let count = reply
            .body
            .read(&mut buffer)
            .context("Reading game database")?;
        if count == 0 {
            break;
        }
        bytes += count as u64;
        ensure!(bytes <= asset.size, "Archive exceeded its published size");
        hash.update(&buffer[..count]);
        file.write_all(&buffer[..count])?;
        progress(Progress::Download(bytes, asset.size));
    }
    ensure!(
        bytes == asset.size && format!("{:x}", hash.finalize()) == digest,
        "Incomplete download or SHA-256 mismatch"
    );
    cancel.check()?;
    file.rewind()?;
    let info = DatabaseInfo {
        release: tag,
        url,
        sha256: digest,
        bytes,
        checked: now(),
        installed: now(),
        catalogs: 0,
        entries: 0,
        etag,
    };
    store.install_database(file, info, previous.as_ref(), cancel, progress)
}

/// Suggestions never enter the catalog, local match evidence or scan history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggestion {
    pub title: String,
    pub system: Option<String>,
    pub source: Option<String>,
}
pub fn unknown_sha1(record: &FileRecord) -> Option<&str> {
    if record.result.status != Verification::Unknown {
        return None;
    }
    let hash = record.digests.as_ref()?.sha1.as_deref()?;
    valid_sha1(hash).then_some(hash)
}
fn valid_sha1(hash: &str) -> bool {
    hash.len() == 40 && hash.bytes().all(|b| b.is_ascii_hexdigit())
}

/// One user-requested lookup, no redirects or automatic second request.
pub fn lookup(store: &Store, sha1: &str, cancel: &Cancellation) -> Result<Option<Suggestion>> {
    lookup_with(store, &Https::new(0), sha1, cancel)
}

fn lookup_with(
    store: &Store,
    client: &impl Client,
    sha1: &str,
    cancel: &Cancellation,
) -> Result<Option<Suggestion>> {
    ensure!(valid_sha1(sha1), "Invalid SHA-1");
    let reply = request(
        store,
        client,
        HASHEOUS,
        &format!("{LOOKUP}{sha1}"),
        None,
        cancel,
    )?;
    if reply.status == 404 {
        return Ok(None);
    }
    ensure!(
        reply.status == 200,
        "Hasheous lookup failed (HTTP {})",
        reply.status
    );
    let data: serde_json::Value = json(reply)?;
    cancel.check()?;
    let text = |field: &str| {
        data.pointer(field)?
            .as_str()
            .map(str::trim)
            .filter(|v| !v.is_empty() && v.len() <= 512 && !v.chars().any(char::is_control))
    };
    if let Some(returned) = data
        .pointer("/signature/rom/sha1")
        .and_then(serde_json::Value::as_str)
        .filter(|s| !s.is_empty())
    {
        ensure!(
            sha1.eq_ignore_ascii_case(returned),
            "Hasheous returned a different SHA-1"
        );
    }
    let title = text("/name")
        .or_else(|| text("/signature/game/name"))
        .context("No readable title in the Hasheous response")?;
    Ok(Some(Suggestion {
        title: title.into(),
        system: text("/platform/name")
            .or_else(|| text("/signature/game/system"))
            .map(String::from),
        source: text("/signature/rom/signatureSource").map(String::from),
    }))
}

#[cfg(test)]
mod tests;
