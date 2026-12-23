use crate::types::*;
use reqwest::header::{AUTHORIZATION, HeaderMap, HeaderName, HeaderValue};
use reqwest::{Method, Url};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::time::Duration;
use thiserror::Error;

const POCKET_HEADER_NAME: HeaderName = HeaderName::from_static("x-pocket");
const POCKET_HEADER_VALUE: HeaderValue = HeaderValue::from_static("1");

/// The total time limit of a normal request (SEC-11). The event stream, uploads, and downloads have none.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);

/// The total time limit of a request to a route that can work for minutes before it answers:
/// package installs and updates, design renders, sandbox VMs, git work on worktrees (SEC-11).
pub const LONG_REQUEST_TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// Which total time limit a request has (SEC-11).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RequestLimit {
    /// [`REQUEST_TIMEOUT`]: most routes answer in seconds.
    Normal,
    /// [`LONG_REQUEST_TIMEOUT`]: the route does long work before it answers.
    Long,
}

/// The largest JSON or text answer that the client reads (SEC-11).
pub const MAX_JSON_BODY_BYTES: usize = 64 * 1024 * 1024;

/// The largest download body that the client reads into memory (X-237).
pub const MAX_DOWNLOAD_BODY_BYTES: usize = 2 * 1024 * 1024 * 1024;

/// The largest image of a reply: the limit of the server for an image.
pub const MAX_REPLY_IMAGE_BYTES: usize = 25 * 1024 * 1024;

/// The largest error answer that the client reads for its message.
const MAX_ERROR_BODY_BYTES: usize = 1024 * 1024;

mod sessions;
pub mod widgets;
mod conversation;
mod composer;
pub use composer::MAX_UPLOAD_ERROR_BODY_BYTES;
mod settings;
pub use settings::SignInLink;
mod people;
mod providers;
mod tools;
pub use tools::MAX_BROWSER_FRAME_BYTES;
mod boards;
mod extensions;
mod x_builtin;
pub use x_builtin::{MAX_PCM_BODY_BYTES, PippenSpeechStream, UPDATE_APPLY_TIMEOUT};
mod design;
pub use design::DesignSessionStream;
mod x_gondolin;
mod x_relay;
mod x_subscription_usage;

#[cfg(test)]
pub(crate) mod test_support;

#[derive(Debug, Error)]
pub enum ProtocolError {
    #[error("HTTP request failed: {0}")]
    Http(#[from] reqwest::Error),

    #[error("API error (HTTP {status}): {message}")]
    Api { status: u16, message: String },

    #[error("JSON serialization/deserialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Invalid URL: {0}")]
    InvalidUrl(String),

    #[error("Invalid path segment: {0}")]
    InvalidPathSegment(String),

    #[error("Disconnected from server")]
    Disconnected,

    #[error("The server's answer is larger than {}", format_byte_limit(*.limit))]
    TooLarge { limit: usize },
}

fn format_byte_limit(limit: usize) -> String {
    const KIB: usize = 1024;
    const MIB: usize = 1024 * 1024;
    const GIB: usize = 1024 * 1024 * 1024;
    if limit >= GIB && limit.is_multiple_of(GIB) {
        format!("{} GB", limit / GIB)
    } else if limit >= MIB && limit.is_multiple_of(MIB) {
        format!("{} MB", limit / MIB)
    } else if limit >= KIB && limit.is_multiple_of(KIB) {
        format!("{} KB", limit / KIB)
    } else {
        format!("{limit} bytes")
    }
}

#[derive(Clone)]
pub struct PocketClient {
    http: reqwest::Client,
    base_url: String,
    token: String,
    request_timeout: Duration,
    long_request_timeout: Duration,
    max_download_bytes: usize,
}

impl std::fmt::Debug for PocketClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PocketClient")
            .field("base_url", &self.base_url)
            .field("token", &"***")
            .finish_non_exhaustive()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApiErrorBody {
    error: Option<String>,
    message: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct IdResponse {
    id: ConversationId,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PathBody<'a> {
    path: &'a str,
}

#[derive(Serialize)]
struct EmptyBody {}

impl PocketClient {
    pub fn new(base_url: impl Into<String>, token: impl Into<String>) -> Result<Self, ProtocolError> {
        let raw = base_url.into();
        let normalized = normalize_base_url(&raw)?;
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;

        Ok(Self {
            http,
            base_url: normalized,
            token: token.into(),
            request_timeout: REQUEST_TIMEOUT,
            long_request_timeout: LONG_REQUEST_TIMEOUT,
            max_download_bytes: MAX_DOWNLOAD_BODY_BYTES,
        })
    }

    pub fn with_http_client(
        http: reqwest::Client,
        base_url: impl Into<String>,
        token: impl Into<String>,
    ) -> Result<Self, ProtocolError> {
        let raw = base_url.into();
        let normalized = normalize_base_url(&raw)?;
        Ok(Self {
            http,
            base_url: normalized,
            token: token.into(),
            request_timeout: REQUEST_TIMEOUT,
            long_request_timeout: LONG_REQUEST_TIMEOUT,
            max_download_bytes: MAX_DOWNLOAD_BODY_BYTES,
        })
    }

    /// Sets the total time limit of a normal request ([`REQUEST_TIMEOUT`] by default).
    #[must_use]
    pub fn with_request_timeout(mut self, timeout: Duration) -> Self {
        self.request_timeout = timeout;
        self
    }

    /// Sets the total time limit of a request to a slow route ([`LONG_REQUEST_TIMEOUT`] by default).
    #[must_use]
    pub fn with_long_request_timeout(mut self, timeout: Duration) -> Self {
        self.long_request_timeout = timeout;
        self
    }

    /// Sets the largest download body that the client reads ([`MAX_DOWNLOAD_BODY_BYTES`] by default).
    #[must_use]
    pub fn with_max_download_bytes(mut self, limit: usize) -> Self {
        self.max_download_bytes = limit;
        self
    }

    pub(crate) fn timeout_of(&self, limit: RequestLimit) -> Duration {
        match limit {
            RequestLimit::Normal => self.request_timeout,
            RequestLimit::Long => self.long_request_timeout,
        }
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    pub fn http(&self) -> &reqwest::Client {
        &self.http
    }

    pub fn with_token(&self, token: impl Into<String>) -> Self {
        Self {
            http: self.http.clone(),
            base_url: self.base_url.clone(),
            token: token.into(),
            request_timeout: self.request_timeout,
            long_request_timeout: self.long_request_timeout,
            max_download_bytes: self.max_download_bytes,
        }
    }

    /// Generates a fresh unique client request/tab identifier.
    pub fn new_request_id() -> String {
        uuid::Uuid::new_v4().to_string()
    }

    pub(crate) fn build_url(
        &self,
        path: &str,
        query: &[(&str, &str)],
    ) -> Result<Url, ProtocolError> {
        check_path_segments(path)?;
        // Join path relative to base_url (preserving any base path prefix if present).
        let joined = if path.starts_with('/') {
            format!("{}{}", self.base_url, path)
        } else {
            format!("{}/{}", self.base_url, path)
        };
        let mut url = Url::parse(&joined)
            .map_err(|e| ProtocolError::InvalidUrl(format!("{joined}: {e}")))?;

        if !query.is_empty() {
            let mut pairs = url.query_pairs_mut();
            for (k, v) in query {
                pairs.append_pair(k, v);
            }
        }
        Ok(url)
    }

    pub(crate) fn auth_headers(&self, include_auth: bool, is_mutating: bool) -> HeaderMap {
        let mut headers = HeaderMap::new();
        if include_auth && !self.token.is_empty() {
            let value = format!("Bearer {}", self.token);
            if let Ok(hv) = HeaderValue::from_str(&value) {
                headers.insert(AUTHORIZATION, hv);
            }
        }
        if is_mutating {
            headers.insert(POCKET_HEADER_NAME, POCKET_HEADER_VALUE);
        }
        headers
    }

    /// Sends a request with no total time limit (downloads, long polls, audio).
    async fn send_request(
        &self,
        method: Method,
        url: Url,
        include_auth: bool,
        include_pocket_header: bool,
        json_body: Option<String>,
    ) -> Result<reqwest::Response, ProtocolError> {
        self.send_request_within(method, url, include_auth, include_pocket_header, json_body, None)
            .await
    }

    /// Sends a request that fails when it and its answer take longer than its time limit (SEC-11).
    async fn send_limited_request(
        &self,
        method: Method,
        url: Url,
        include_auth: bool,
        include_pocket_header: bool,
        json_body: Option<String>,
        limit: RequestLimit,
    ) -> Result<reqwest::Response, ProtocolError> {
        let timeout = Some(self.timeout_of(limit));
        self.send_request_within(method, url, include_auth, include_pocket_header, json_body, timeout)
            .await
    }

    async fn send_request_within(
        &self,
        method: Method,
        url: Url,
        include_auth: bool,
        include_pocket_header: bool,
        json_body: Option<String>,
        timeout: Option<Duration>,
    ) -> Result<reqwest::Response, ProtocolError> {
        let is_mutating =
            include_pocket_header || matches!(method, Method::POST | Method::PUT | Method::DELETE);
        let headers = self.auth_headers(include_auth, is_mutating);

        let mut req = self.http.request(method, url).headers(headers);
        if let Some(limit) = timeout {
            req = req.timeout(limit);
        }
        if let Some(body) = json_body {
            req = req
                .header(reqwest::header::CONTENT_TYPE, "application/json")
                .body(body);
        }

        let resp = req.send().await?;
        let status = resp.status();
        if !status.is_success() {
            if let Some(err) = redirect_error(&resp) {
                return Err(err);
            }
            let text = read_error_text(resp).await;
            return Err(api_error(status, &text));
        }
        Ok(resp)
    }

    async fn get_json_with_query<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, &str)],
        include_auth: bool,
    ) -> Result<T, ProtocolError> {
        let url = self.build_url(path, query)?;
        let resp = self
            .send_limited_request(Method::GET, url, include_auth, false, None, RequestLimit::Normal)
            .await?;
        read_json(resp).await
    }

    async fn get_json_with_query_and_pocket_header<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, &str)],
    ) -> Result<T, ProtocolError> {
        self.get_pocket_json_within(path, query, RequestLimit::Normal)
            .await
    }

    async fn get_pocket_json_within<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, &str)],
        limit: RequestLimit,
    ) -> Result<T, ProtocolError> {
        let url = self.build_url(path, query)?;
        let resp = self
            .send_limited_request(Method::GET, url, true, true, None, limit)
            .await?;
        read_json(resp).await
    }

    /// GET JSON with `X-Pocket: 1` from a route that does long work ([`LONG_REQUEST_TIMEOUT`]).
    pub(crate) async fn get_json_with_pocket_header_long<T: DeserializeOwned>(
        &self,
        path: &str,
    ) -> Result<T, ProtocolError> {
        self.get_pocket_json_within(path, &[], RequestLimit::Long)
            .await
    }

    async fn get_text_with_query(
        &self,
        path: &str,
        query: &[(&str, &str)],
    ) -> Result<String, ProtocolError> {
        let url = self.build_url(path, query)?;
        let resp = self
            .send_limited_request(Method::GET, url, true, false, None, RequestLimit::Normal)
            .await?;
        let bytes = read_body_capped(resp, MAX_JSON_BODY_BYTES).await?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    async fn get_bytes_with_query(
        &self,
        path: &str,
        query: &[(&str, &str)],
    ) -> Result<Vec<u8>, ProtocolError> {
        let url = self.build_url(path, query)?;
        let resp = self
            .send_request(Method::GET, url, true, false, None)
            .await?;
        read_body_capped(resp, self.max_download_bytes).await
    }

    pub async fn get_json<T: DeserializeOwned>(&self, path: &str) -> Result<T, ProtocolError> {
        self.get_json_with_query(path, &[], true).await
    }

    /// GET JSON with the `X-Pocket: 1` header attached (required for `/api/x/*` extension routes).
    pub async fn get_json_with_pocket_header<T: DeserializeOwned>(
        &self,
        path: &str,
    ) -> Result<T, ProtocolError> {
        self.get_json_with_query_and_pocket_header(path, &[]).await
    }

    pub async fn get_text(&self, path: &str) -> Result<String, ProtocolError> {
        self.get_text_with_query(path, &[]).await
    }

    async fn post_json_with_query<B: Serialize + ?Sized, T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, &str)],
        body: &B,
    ) -> Result<T, ProtocolError> {
        self.post_json_within(path, query, body, RequestLimit::Normal)
            .await
    }

    async fn post_json_within<B: Serialize + ?Sized, T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, &str)],
        body: &B,
        limit: RequestLimit,
    ) -> Result<T, ProtocolError> {
        let url = self.build_url(path, query)?;
        let payload = serde_json::to_string(body)?;
        let resp = self
            .send_limited_request(Method::POST, url, true, true, Some(payload), limit)
            .await?;
        read_json(resp).await
    }

    /// POST JSON to a route that does long work before it answers ([`LONG_REQUEST_TIMEOUT`]).
    pub(crate) async fn post_json_long<B: Serialize + ?Sized, T: DeserializeOwned>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<T, ProtocolError> {
        self.post_json_within(path, &[], body, RequestLimit::Long)
            .await
    }

    pub async fn post_json<B: Serialize + ?Sized, T: DeserializeOwned>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<T, ProtocolError> {
        self.post_json_with_query(path, &[], body).await
    }

    pub async fn put_json<B: Serialize + ?Sized, T: DeserializeOwned>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<T, ProtocolError> {
        let url = self.build_url(path, &[])?;
        let payload = serde_json::to_string(body)?;
        let resp = self
            .send_limited_request(Method::PUT, url, true, true, Some(payload), RequestLimit::Normal)
            .await?;
        read_json(resp).await
    }

    pub async fn delete_json<T: DeserializeOwned>(&self, path: &str) -> Result<T, ProtocolError> {
        self.delete_json_within(path, RequestLimit::Normal).await
    }

    /// DELETE on a route that does long work before it answers ([`LONG_REQUEST_TIMEOUT`]).
    pub(crate) async fn delete_json_long<T: DeserializeOwned>(
        &self,
        path: &str,
    ) -> Result<T, ProtocolError> {
        self.delete_json_within(path, RequestLimit::Long).await
    }

    async fn delete_json_within<T: DeserializeOwned>(
        &self,
        path: &str,
        limit: RequestLimit,
    ) -> Result<T, ProtocolError> {
        let url = self.build_url(path, &[])?;
        let resp = self
            .send_limited_request(Method::DELETE, url, true, true, None, limit)
            .await?;
        read_json(resp).await
    }

    /// POST raw bytes with their `Content-Type` and `X-Pocket: 1`, and read a JSON answer.
    async fn post_bytes<T: DeserializeOwned>(
        &self,
        path: &str,
        content_type: &str,
        bytes: Vec<u8>,
    ) -> Result<T, ProtocolError> {
        let url = self.build_url(path, &[])?;
        let resp = self
            .http
            .post(url)
            .headers(self.auth_headers(true, true))
            .header(reqwest::header::CONTENT_TYPE, content_type)
            .body(bytes)
            .send()
            .await?;
        let status = resp.status();
        if !status.is_success() {
            if let Some(err) = redirect_error(&resp) {
                return Err(err);
            }
            let text = read_error_text(resp).await;
            return Err(api_error(status, &text));
        }
        read_json(resp).await
    }
}

/// Reads an answer body, and fails when it is larger than `limit` bytes (SEC-11). A body that says
/// it is too large is refused before it is read.
async fn read_body_capped(
    mut resp: reqwest::Response,
    limit: usize,
) -> Result<Vec<u8>, ProtocolError> {
    let too_large = || ProtocolError::TooLarge { limit };
    if resp
        .content_length()
        .is_some_and(|len| len > limit as u64)
    {
        return Err(too_large());
    }
    let mut body = Vec::new();
    while let Some(chunk) = resp.chunk().await? {
        if chunk.len() > limit - body.len() {
            return Err(too_large());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// Reads a JSON answer of at most [`MAX_JSON_BODY_BYTES`].
async fn read_json<T: DeserializeOwned>(resp: reqwest::Response) -> Result<T, ProtocolError> {
    let bytes = read_body_capped(resp, MAX_JSON_BODY_BYTES).await?;
    Ok(serde_json::from_slice(&bytes)?)
}

/// Reads the text of an error answer; a body that cannot be read or is too large gives no text.
async fn read_error_text(resp: reqwest::Response) -> String {
    read_body_capped(resp, MAX_ERROR_BODY_BYTES)
        .await
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .unwrap_or_default()
}

/// The client does not follow redirects (SEC-12): a 3xx answer is an error that names the target.
fn redirect_error(resp: &reqwest::Response) -> Option<ProtocolError> {
    let status = resp.status();
    if !status.is_redirection() {
        return None;
    }
    let target = resp
        .headers()
        .get(reqwest::header::LOCATION)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let message = match target {
        Some(to) => format!("The server redirected the request to {to}. Redirects are not followed."),
        None => "The server redirected the request. Redirects are not followed.".to_string(),
    };
    Some(ProtocolError::Api {
        status: status.as_u16(),
        message,
    })
}

/// Refuses a request path with an empty, `.` or `..` segment (SEC-10). The URL parser removes dot
/// segments (also `%2e` forms, and `\` counts as `/`), so such a path can reach another API route.
fn check_path_segments(path: &str) -> Result<(), ProtocolError> {
    let path_only = path.split(['?', '#']).next().unwrap_or_default();
    let path_only = path_only.strip_prefix('/').unwrap_or(path_only);
    for segment in path_only.split(['/', '\\']) {
        let cleaned: String = segment
            .chars()
            .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
            .collect::<String>()
            .to_ascii_lowercase()
            .replace("%2e", ".");
        if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
            return Err(ProtocolError::InvalidPathSegment(
                "a path segment is empty, '.' or '..'".to_string(),
            ));
        }
    }
    Ok(())
}

/// The error for a failed answer: the server's `error` or `message`, its text, or the status.
fn api_error(status: reqwest::StatusCode, text: &str) -> ProtocolError {
    let status_code = status.as_u16();
    let message = extract_error_message(text)
        .or_else(|| {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                status.canonical_reason().map(str::to_string)
            } else {
                Some(trimmed.to_string())
            }
        })
        .unwrap_or_else(|| format!("HTTP {status_code}"));
    ProtocolError::Api {
        status: status_code,
        message,
    }
}

fn normalize_base_url(raw: &str) -> Result<String, ProtocolError> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err(ProtocolError::InvalidUrl("URL is empty".to_string()));
    }

    let parsed = Url::parse(trimmed)
        .map_err(|e| ProtocolError::InvalidUrl(format!("{trimmed}: {e}")))?;

    match parsed.scheme() {
        "http" | "https" => {}
        other => {
            return Err(ProtocolError::InvalidUrl(format!(
                "unsupported URL scheme '{other}'"
            )));
        }
    }

    if parsed.host_str().is_none() {
        return Err(ProtocolError::InvalidUrl(format!(
            "missing host in URL '{trimmed}'"
        )));
    }

    Ok(trimmed.to_string())
}

fn extract_error_message(body: &str) -> Option<String> {
    let parsed: ApiErrorBody = serde_json::from_str(body).ok()?;
    parsed
        .error
        .filter(|s| !s.trim().is_empty())
        .or_else(|| parsed.message.filter(|s| !s.trim().is_empty()))
}

/// Approval IDs may contain `/` (e.g. `<call>/<n>`), which the server expects as
/// separate path segments (`parts.slice(1).join("/")`). Encode each segment without
/// encoding the `/` separator itself.
fn encode_approval_path(approval_id: &str) -> String {
    approval_id
        .split('/')
        .map(percent_encode_segment)
        .collect::<Vec<_>>()
        .join("/")
}

/// Encodes one path segment. An empty, `.` or `..` result is refused later by `build_url`.
fn percent_encode_segment(segment: &str) -> String {
    let mut out = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            use std::fmt::Write;
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_base_url_strips_trailing_slash_and_validates() {
        let client = PocketClient::new("  http://127.0.0.1:8787///  ", "tok").unwrap();
        assert_eq!(client.base_url(), "http://127.0.0.1:8787");
        assert_eq!(client.token(), "tok");

        assert!(matches!(
            PocketClient::new("", "tok"),
            Err(ProtocolError::InvalidUrl(_))
        ));
        assert!(matches!(
            PocketClient::new("ftp://example.com", "tok"),
            Err(ProtocolError::InvalidUrl(_))
        ));
    }

    #[test]
    fn headers_attach_auth_and_x_pocket_for_mutating() {
        let client = PocketClient::new("http://127.0.0.1:8787", "secret").unwrap();
        let get_headers = client.auth_headers(true, false);
        assert_eq!(
            get_headers.get(AUTHORIZATION).unwrap().to_str().unwrap(),
            "Bearer secret"
        );
        assert!(get_headers.get("x-pocket").is_none());

        let post_headers = client.auth_headers(true, true);
        assert_eq!(
            post_headers.get(AUTHORIZATION).unwrap().to_str().unwrap(),
            "Bearer secret"
        );
        assert_eq!(
            post_headers.get("x-pocket").unwrap().to_str().unwrap(),
            "1"
        );

        let unauth_headers = client.auth_headers(false, false);
        assert!(unauth_headers.get(AUTHORIZATION).is_none());
    }

    #[test]
    fn approval_path_preserves_slashes() {
        assert_eq!(encode_approval_path("call_1/0"), "call_1/0");
        assert_eq!(encode_approval_path("call 1/a?b"), "call%201/a%3Fb");
    }

    async fn spawn_mock_once(response_json: &'static str) -> (String, tokio::task::JoinHandle<String>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut buf = Vec::new();
            let mut tmp = [0u8; 4096];
            let header_end;
            loop {
                let n = stream.read(&mut tmp).await.unwrap();
                assert!(n > 0, "unexpected EOF before headers");
                buf.extend_from_slice(&tmp[..n]);
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    header_end = pos + 4;
                    break;
                }
            }
            let headers_str = String::from_utf8_lossy(&buf[..header_end]).to_string();
            let content_len: usize = headers_str
                .lines()
                .find_map(|line| {
                    let (k, v) = line.split_once(':')?;
                    if k.eq_ignore_ascii_case("content-length") {
                        v.trim().parse().ok()
                    } else {
                        None
                    }
                })
                .unwrap_or(0);
            while buf.len() < header_end + content_len {
                let n = stream.read(&mut tmp).await.unwrap();
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&tmp[..n]);
            }

            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                response_json.len(),
                response_json
            );
            stream.write_all(resp.as_bytes()).await.unwrap();
            let _ = stream.shutdown().await;
            String::from_utf8_lossy(&buf).to_string()
        });
        (format!("http://{addr}"), handle)
    }

    #[tokio::test]
    async fn gallery_get_attaches_x_pocket_header_and_extracts_reach() {
        let (base, server) =
            spawn_mock_once(r#"{"entries":{"foo":{"pin":"abc","status":"ok"}}}"#).await;
        let client = PocketClient::new(base, "tok").unwrap();

        let reach = client.gallery_reach().await.unwrap();
        assert_eq!(reach["foo"]["pin"], "abc");

        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("GET /api/x/gallery/reach HTTP/1.1\r\n"));
        assert!(raw_req.to_ascii_lowercase().contains("x-pocket: 1\r\n"));
        assert!(raw_req.to_ascii_lowercase().contains("authorization: bearer tok\r\n"));
    }

    #[tokio::test]
    async fn gallery_index_refresh_query_and_header() {
        let (base, server) =
            spawn_mock_once(r#"{"address":"https://example.com","entries":[],"installed":[]}"#)
                .await;
        let client = PocketClient::new(base, "tok").unwrap();

        let idx = client.gallery_index(true).await.unwrap();
        assert_eq!(idx.address, "https://example.com");

        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("GET /api/x/gallery/index?refresh=1 HTTP/1.1\r\n"));
        assert!(raw_req.to_ascii_lowercase().contains("x-pocket: 1\r\n"));
    }

    #[tokio::test]
    async fn update_setting_and_auto_compact_and_budget_bodies() {
        // update_setting sends single-key object
        let (base, server) = spawn_mock_once(r#"{"ok":true}"#).await;
        let client = PocketClient::new(base, "tok").unwrap();
        client
            .update_setting("worktreesEnabled", serde_json::json!(true))
            .await
            .unwrap();
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("POST /api/settings HTTP/1.1\r\n"));
        assert!(raw_req.ends_with(r#"{"worktreesEnabled":true}"#));

        // set_model_auto_compact sends null when clearing tokens
        let (base, server) =
            spawn_mock_once(r#"{"modelAutoCompactAt":{"anthropic/claude":120000}}"#).await;
        let client = PocketClient::new(base, "tok").unwrap();
        let map = client
            .set_model_auto_compact("anthropic/claude", None)
            .await
            .unwrap();
        assert_eq!(map.get("anthropic/claude"), Some(&120000));
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("POST /api/model-auto-compact HTTP/1.1\r\n"));
        assert!(raw_req.ends_with(r#"{"model":"anthropic/claude","tokens":null}"#));

        // set_session_budget sends null budget when clearing
        let (base, server) = spawn_mock_once(r#"{"total":1.5,"sessions":[],"people":[]}"#).await;
        let client = PocketClient::new(base, "tok").unwrap();
        let summary = client.set_session_budget(4, None).await.unwrap();
        assert_eq!(summary.total, Some(1.5));
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("POST /api/spend HTTP/1.1\r\n"));
        assert!(raw_req.ends_with(r#"{"session":4,"budget":null}"#));
    }

    #[tokio::test]
    async fn memory_approve_and_pip_and_browser_wrappers() {
        let (base, server) = spawn_mock_once(r#"{"id":"l1"}"#).await;
        let client = PocketClient::new(base, "tok").unwrap();
        let _ = client
            .approve_memory(3, "les 1", Some("remember this"), None, true)
            .await
            .unwrap();
        let raw_req = server.await.unwrap();
        assert!(
            raw_req.starts_with("POST /api/c/3/memory/les%201/approve?pending=all HTTP/1.1\r\n")
        );
        assert!(raw_req.ends_with(r#"{"text":"remember this"}"#));

        let (base, server) = spawn_mock_once(r#"{"pip":{"id":99,"busy":false}}"#).await;
        let client = PocketClient::new(base, "tok").unwrap();
        let pip = client.toggle_pip("conn-1", true, 1).await.unwrap().unwrap();
        assert_eq!(pip.id, 99);
        assert!(!pip.busy);
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("POST /api/pip HTTP/1.1\r\n"));

        let (base, server) =
            spawn_mock_once(r#"{"entries":[{"seq":1,"level":"error","text":"boom"}]}"#).await;
        let client = PocketClient::new(base, "tok").unwrap();
        let logs = client.get_browser_console(3).await.unwrap();
        assert_eq!(logs.len(), 1);
        assert_eq!(logs[0].text, "boom");
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("GET /api/c/3/browser/console HTTP/1.1\r\n"));
    }

    async fn spawn_mock_raw(
        status_line: &'static str,
        extra_headers: &'static str,
        body: &'static [u8],
    ) -> (String, tokio::task::JoinHandle<Vec<u8>>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut buf = Vec::new();
            let mut tmp = [0u8; 4096];
            let header_end;
            loop {
                let n = stream.read(&mut tmp).await.unwrap();
                assert!(n > 0, "unexpected EOF before headers");
                buf.extend_from_slice(&tmp[..n]);
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    header_end = pos + 4;
                    break;
                }
            }
            let headers_str = String::from_utf8_lossy(&buf[..header_end]).to_string();
            let content_len: usize = headers_str
                .lines()
                .find_map(|line| {
                    let (k, v) = line.split_once(':')?;
                    if k.eq_ignore_ascii_case("content-length") {
                        v.trim().parse().ok()
                    } else {
                        None
                    }
                })
                .unwrap_or(0);
            while buf.len() < header_end + content_len {
                let n = stream.read(&mut tmp).await.unwrap();
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&tmp[..n]);
            }

            let mut resp = format!(
                "HTTP/1.1 {status_line}\r\n{extra_headers}Content-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            )
            .into_bytes();
            resp.extend_from_slice(body);
            stream.write_all(&resp).await.unwrap();
            let _ = stream.shutdown().await;
            buf
        });
        (format!("http://{addr}"), handle)
    }

    #[tokio::test]
    async fn web_parity_endpoints_upload_browser_frame_history_and_extensions() {
        // 1. upload_attachment sends raw bytes + Content-Type + X-Pocket: 1
        let (base, server) = spawn_mock_once(
            r#"{"path":"/tmp/up/a.png","name":"a.png","mime":"image/png","size":4}"#,
        )
        .await;
        let client = PocketClient::new(base, "tok").unwrap();
        let up = client
            .upload_attachment(7, "my img.png", "image/png", vec![0x89, 0x50, 0x4E, 0x47])
            .await
            .unwrap();
        assert_eq!(up.path, "/tmp/up/a.png");
        assert_eq!(up.size, 4);
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("POST /api/c/7/upload?name=my+img.png HTTP/1.1\r\n"));
        assert!(raw_req.to_ascii_lowercase().contains("x-pocket: 1\r\n"));
        assert!(raw_req.to_ascii_lowercase().contains("content-type: image/png\r\n"));

        // 2. fetch_browser_frame 200 with headers & 204 with x-closed
        let (base, server) = spawn_mock_raw(
            "200 OK",
            "Content-Type: image/jpeg\r\nx-seq: 42\r\nx-width: 1280\r\nx-height: 720\r\n",
            b"\xff\xd8\xff",
        )
        .await;
        let client = PocketClient::new(base, "tok").unwrap();
        match client.fetch_browser_frame(5, 41).await.unwrap() {
            BrowserFramePoll::Frame(f) => {
                assert_eq!(f.seq, 42);
                assert_eq!(f.width, 1280);
                assert_eq!(f.height, 720);
                assert_eq!(f.jpeg, b"\xff\xd8\xff");
            }
            other => panic!("expected frame, got {other:?}"),
        }
        let raw = String::from_utf8_lossy(&server.await.unwrap()).to_string();
        assert!(raw.starts_with("GET /api/c/5/browser/frame?after=41 HTTP/1.1\r\n"));

        let (base, _server) = spawn_mock_raw("204 No Content", "x-closed: 1\r\n", b"").await;
        let client = PocketClient::new(base, "tok").unwrap();
        assert_eq!(
            client.fetch_browser_frame(5, 42).await.unwrap(),
            BrowserFramePoll::NoChange { closed: true }
        );

        // 3. load_history parses array response from pi-pocket server
        let (base, server) =
            spawn_mock_once(r#"[{"kind":"user","id":10,"text":"older"}]"#).await;
        let client = PocketClient::new(base, "tok").unwrap();
        let page = client.load_history(9, Some(20), None, None).await.unwrap();
        assert_eq!(page.entries.len(), 1);
        assert_eq!(page.next_before, Some(10));
        assert!(!page.has_more);
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("GET /api/c/9/history?before=20 HTTP/1.1\r\n"));

        // 4. respond_approval_with_values sends values map + source: "app"
        let (base, server) = spawn_mock_once(r#"{"ok":true}"#).await;
        let client = PocketClient::new(base, "tok").unwrap();
        let mut vals = HashMap::new();
        vals.insert("choice".to_string(), "Yes".to_string());
        client
            .respond_approval_with_values("call_1/0", true, Some(vals))
            .await
            .unwrap();
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("POST /api/approvals/call_1/0 HTTP/1.1\r\n"));
        assert!(raw_req.contains(r#""source":"app""#));
        assert!(raw_req.contains(r#""choice":"Yes""#));

        // 5. set_folder_favorite uses `{ path, starred }` and create_folder uses `/api/fs`
        let (base, server) = spawn_mock_once(r#"{"ok":true}"#).await;
        let client = PocketClient::new(base, "tok").unwrap();
        client.set_folder_favorite("/tmp/proj", true).await.unwrap();
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("POST /api/folder-favorites HTTP/1.1\r\n"));
        assert!(raw_req.ends_with(r#"{"path":"/tmp/proj","starred":true}"#));

        // 6. Built-in extensions attach X-Pocket: 1 on GET and POST
        let (base, server) =
            spawn_mock_once(r#"{"tags":{"42":["urgent","backend"]}}"#).await;
        let client = PocketClient::new(base, "tok").unwrap();
        let tags = client.get_session_tags().await.unwrap();
        assert_eq!(tags.tags["42"], vec!["urgent", "backend"]);
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("GET /api/x/session-tags/tags HTTP/1.1\r\n"));
        assert!(raw_req.to_ascii_lowercase().contains("x-pocket: 1\r\n"));

        let (base, server) = spawn_mock_once(
            r#"{"version":"0.36.1","installKind":"git","repository":"org/repo","beta":false,"available":true,"blockers":[],"cautions":[],"busy":0,"supervised":true,"rollback":true}"#,
        )
        .await;
        let client = PocketClient::new(base, "tok").unwrap();
        let status = client.get_updates_status().await.unwrap();
        assert_eq!(status.version, "0.36.1");
        assert!(status.available);
        assert_eq!(status.busy, 0);
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("GET /api/x/updates/status HTTP/1.1\r\n"));
        assert!(raw_req.to_ascii_lowercase().contains("x-pocket: 1\r\n"));

        let (base, server) = spawn_mock_once(r#"{"job":null}"#).await;
        let client = PocketClient::new(base, "tok").unwrap();
        let job = client.cleanup_job().await.unwrap();
        assert!(job.job.is_none());
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("GET /api/x/session-cleanup/job HTTP/1.1\r\n"));
        assert!(raw_req.to_ascii_lowercase().contains("x-pocket: 1\r\n"));

        // 7. get_background_output uses attempt_id string & chars query
        let (base, server) = spawn_mock_once(
            r#"{"text":"hello\n","from":0,"to":6,"skipped":0,"item":{"id":"000202","status":"exited","endedAt":1797539435747.1414}}"#,
        )
        .await;
        let client = PocketClient::new(base, "tok").unwrap();
        let bg_out = client
            .get_background_output(1624775, "000202", None, Some(20_000))
            .await
            .unwrap();
        assert_eq!(bg_out.text, "hello\n");
        assert_eq!(bg_out.to, 6);
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with(
            "GET /api/c/1624775/background/000202/output?chars=20000 HTTP/1.1\r\n"
        ));
        assert!(raw_req.to_ascii_lowercase().contains("x-pocket: 1\r\n"));

        // 8. get_agy_diff attaches X-Pocket: 1 and URL-encodes path query
        let (base, server) = spawn_mock_once(
            r#"{"path":"src/main.rs","state":"modified","diff":"@@ -1 +1 @@\n-a\n+b\n","added":1,"removed":1,"clipped":false}"#,
        )
        .await;
        let client = PocketClient::new(base, "tok").unwrap();
        let diff = client
            .get_agy_diff(1624775, "000202", "src/main.rs")
            .await
            .unwrap();
        assert_eq!(diff["state"], "modified");
        assert_eq!(diff["added"], 1);
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with(
            "GET /api/x/antigravity/runs/1624775/000202/diff?path=src%2Fmain.rs HTTP/1.1\r\n"
        ));
        assert!(raw_req.to_ascii_lowercase().contains("x-pocket: 1\r\n"));
    }

    #[tokio::test]
    async fn design_deck_slide_is_exclusive_to_png() {
        for format in ["png", "pdf", "pptx", "html"] {
            let (base, server) = spawn_mock_once(r#"{"relative":"exports/deck-v2.png"}"#).await;
            PocketClient::new(base, "tok")
                .unwrap()
                .export_design_with_options(
                    12,
                    "deck",
                    Some(2),
                    format,
                    Some("1280x720"),
                    None,
                    Some(3),
                )
                .await
                .unwrap();
            let req = server.await.unwrap();
            let body: serde_json::Value =
                serde_json::from_str(req.split_once("\r\n\r\n").unwrap().1).unwrap();
            assert_eq!(body["format"], format);
            assert_eq!(
                body.get("slide"),
                (format == "png").then_some(&serde_json::json!(3))
            );
        }
    }

    #[tokio::test]
    async fn design_check_and_fix_send_the_same_mode_and_preset() {
        for fix in [false, true] {
            let (base, server) = spawn_mock_once(r#"{"id":"page","version":1}"#).await;
            let client = PocketClient::new(base, "tok").unwrap();
            if fix {
                client
                    .fix_design_in_mode(
                        12,
                        "page",
                        Some(1),
                        Some("tablet"),
                        Some("dark"),
                        Some("contrast"),
                    )
                    .await
                    .unwrap();
            } else {
                client
                    .check_design_in_mode(
                        12,
                        "page",
                        Some(1),
                        Some("tablet"),
                        Some("dark"),
                        Some("contrast"),
                    )
                    .await
                    .unwrap();
            }
            let req = server.await.unwrap();
            assert!(req.contains(r#""mode":"contrast""#));
            assert!(req.contains(r#""viewport":"tablet""#));
            assert!(req.contains(r#""colorScheme":"dark""#));
        }
    }

    #[tokio::test]
    async fn design_studio_routes_match_server_wire_contract() {
        // 1. GET artifacts
        let (base, server) = spawn_mock_once(
            r#"{"artifacts":[{"id":"landing","title":"Landing","kind":"page","versions":[{"version":1,"size":1200,"createdAt":1000}]}]}"#,
        )
        .await;
        let client = PocketClient::new(base, "tok").unwrap();
        let arts = client.get_design_artifacts(12).await.unwrap();
        assert_eq!(arts.len(), 1);
        assert_eq!(arts[0].id, "landing");
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("GET /api/x/design/c/12/artifacts HTTP/1.1\r\n"));
        assert!(raw_req.to_ascii_lowercase().contains("x-pocket: 1\r\n"));

        // 2. GET design detail
        let (base, server) = spawn_mock_once(r#"{"comments":[],"tweaks":null,"accepted":{}}"#).await;
        let client = PocketClient::new(base, "tok").unwrap();
        let detail = client.get_design_detail(12, "hero page").await.unwrap();
        assert!(detail.comments.is_empty());
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("GET /api/x/design/c/12/designs/hero%20page HTTP/1.1\r\n"));
        assert!(raw_req.to_ascii_lowercase().contains("x-pocket: 1\r\n"));

        // 3. POST add comment defaults empty selector to "body"
        let (base, server) = spawn_mock_once(
            r#"{"comment":{"id":"c1","version":1,"text":"Fix spacing","by":"u1","byName":"You","at":100,"target":{"selector":"body"}}}"#,
        )
        .await;
        let client = PocketClient::new(base, "tok").unwrap();
        let c = client
            .add_design_comment(12, "landing", 1, "Fix spacing", Some("  "))
            .await
            .unwrap();
        assert_eq!(c.id, "c1");
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("POST /api/x/design/c/12/designs/landing/comments HTTP/1.1\r\n"));
        assert!(raw_req.contains(r#""selector":"body""#));

        // 4. POST resolve comment + DELETE comment
        let (base, server) = spawn_mock_once(
            r#"{"comment":{"id":"c1","version":1,"text":"Fix spacing","by":"u1","byName":"You","at":100,"resolved":{"by":"u1","at":200},"target":{"selector":"body"}}}"#,
        )
        .await;
        let client = PocketClient::new(base, "tok").unwrap();
        let c = client
            .resolve_design_comment(12, "landing", "c1", true)
            .await
            .unwrap();
        assert!(c.is_resolved());
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("POST /api/x/design/c/12/designs/landing/comments/c1 HTTP/1.1\r\n"));
        assert!(raw_req.ends_with(r#"{"resolved":true}"#));

        let (base, server) = spawn_mock_once(r#"{}"#).await;
        let client = PocketClient::new(base, "tok").unwrap();
        client.delete_design_comment(12, "landing", "c1").await.unwrap();
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("DELETE /api/x/design/c/12/designs/landing/comments/c1 HTTP/1.1\r\n"));

        // 5. POST restore version includes key
        let (base, server) = spawn_mock_once(r#"{"version":3}"#).await;
        let client = PocketClient::new(base, "tok").unwrap();
        let ver = client.restore_design_version(12, "landing", 1).await.unwrap();
        assert_eq!(ver, 3);
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("POST /api/x/design/c/12/designs/landing/restore HTTP/1.1\r\n"));
        assert!(raw_req.contains(r#""version":1"#));
        assert!(raw_req.contains(r#""key":""#));

        // 6. POST export + GET download
        let (base, server) = spawn_mock_once(
            r#"{"path":"/tmp/exports/landing.png","relative":"exports/landing.png","name":"landing.png","size":1024}"#,
        )
        .await;
        let client = PocketClient::new(base, "tok").unwrap();
        let exp = client
            .export_design(12, "landing", Some(2), "png", Some("desktop"))
            .await
            .unwrap();
        assert_eq!(exp.relative, "exports/landing.png");
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("POST /api/x/design/c/12/export HTTP/1.1\r\n"));
        assert!(raw_req.contains(r#""format":"png""#));
        assert!(raw_req.contains(r#""viewport":"desktop""#));

        let (base, server) =
            spawn_mock_raw("200 OK", "Content-Type: image/png\r\n", b"\x89PNG\r\n").await;
        let client = PocketClient::new(base, "tok").unwrap();
        let bytes = client
            .download_session_file(12, "exports/landing.png")
            .await
            .unwrap();
        assert_eq!(bytes, b"\x89PNG\r\n");
        let raw = String::from_utf8_lossy(&server.await.unwrap()).to_string();
        assert!(raw.starts_with("GET /api/c/12/download?path=exports%2Flanding.png HTTP/1.1\r\n"));

        // 7. GET system & POST system/check
        let (base, server) = spawn_mock_once(r#"{"system":null,"legacy":2048}"#).await;
        let client = PocketClient::new(base, "tok").unwrap();
        let sys = client.get_design_system(12).await.unwrap();
        assert!(!sys.exists());
        assert_eq!(sys.legacy, Some(2048));
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("GET /api/x/design/c/12/system HTTP/1.1\r\n"));
        assert!(raw_req.to_ascii_lowercase().contains("x-pocket: 1\r\n"));

        let (base, server) = spawn_mock_once(
            r#"{"id":"landing","version":2,"report":{"findings":[],"accepted":[],"summary":{"errors":0,"warnings":0,"elements":10},"withoutSystem":true}}"#,
        )
        .await;
        let client = PocketClient::new(base, "tok").unwrap();
        let check = client
            .check_design(12, "landing", Some(2), Some("mobile"), Some("light"))
            .await
            .unwrap();
        assert_eq!(check.version, 2);
        assert!(check.report.without_system);
        let raw_req = server.await.unwrap();
        assert!(raw_req.starts_with("POST /api/x/design/c/12/system/check HTTP/1.1\r\n"));
        assert!(raw_req.contains(r#""viewport":"mobile""#));
        assert!(raw_req.contains(r#""colorScheme":"light""#));
    }

    // T-12: SEC-10, SEC-12, ST-25.

    #[test]
    fn t12_sec10_dot_segments_are_refused() {
        let client = PocketClient::new("http://127.0.0.1:8787", "tok").unwrap();
        let refused = [
            format!("/api/approvals/{}", encode_approval_path("a/../../restart")),
            format!("/api/approvals/{}", encode_approval_path("x/./y")),
            format!("/api/x/gallery/uninstall/{}", percent_encode_segment("..")),
            format!("/api/x/gallery/uninstall/{}", percent_encode_segment(".")),
            format!("/api/x/gallery/uninstall/{}", percent_encode_segment("")),
            format!("/api/c/3/surfaces/{}/act", percent_encode_segment("")),
            "/api/themes/%2e%2E".to_string(),
            "/api/themes/.%2e/restart".to_string(),
            "/api/themes/%2E.".to_string(),
            "/api/themes\\..\\restart".to_string(),
            "/api/themes/.\t./restart".to_string(),
            "/api/themes/..?q=1".to_string(),
        ];
        for path in &refused {
            assert!(
                matches!(
                    client.build_url(path, &[]),
                    Err(ProtocolError::InvalidPathSegment(_))
                ),
                "path {path:?} must be refused"
            );
        }
        let kept = [
            ("/api/x/gallery/uninstall/file.txt", "/api/x/gallery/uninstall/file.txt"),
            ("/api/x/gallery/uninstall/a..b", "/api/x/gallery/uninstall/a..b"),
            ("/api/x/gallery/uninstall/...", "/api/x/gallery/uninstall/..."),
            ("/api/approvals/call_1/0", "/api/approvals/call_1/0"),
        ];
        for (path, want) in kept {
            assert_eq!(client.build_url(path, &[]).unwrap().path(), want);
        }
        let with_query = client
            .build_url("/api/c/1/download", &[("path", "../x")])
            .unwrap();
        assert_eq!(with_query.path(), "/api/c/1/download");
        assert_eq!(percent_encode_segment("a/b?c#d%e"), "a%2Fb%3Fc%23d%25e");
    }

    #[tokio::test]
    async fn t12_sec10_dot_segment_id_sends_no_request() {
        let client = PocketClient::new("http://127.0.0.1:9", "tok").unwrap();
        let err = client
            .respond_approval_with_values("a/../../restart", true, None)
            .await
            .unwrap_err();
        assert!(
            matches!(err, ProtocolError::InvalidPathSegment(_)),
            "got {err:?}"
        );
    }

    async fn t12_spawn_redirect_server(
        location: &'static str,
    ) -> (
        String,
        std::sync::Arc<std::sync::atomic::AtomicUsize>,
        tokio::task::JoinHandle<()>,
    ) {
        use std::sync::atomic::Ordering;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = count.clone();
        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    return;
                };
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                loop {
                    let n = stream.read(&mut tmp).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                        break;
                    }
                }
                let first = seen.fetch_add(1, Ordering::SeqCst) == 0;
                let resp = if first {
                    format!(
                        "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    )
                } else {
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}".to_string()
                };
                let _ = stream.write_all(resp.as_bytes()).await;
                let _ = stream.shutdown().await;
            }
        });
        (format!("http://{addr}"), count, handle)
    }

    #[tokio::test]
    async fn t12_sec12_redirect_is_not_followed() {
        use std::sync::atomic::Ordering;

        let (base, count, server) = t12_spawn_redirect_server("/api/restart").await;
        let client = PocketClient::new(base, "tok").unwrap();
        let res: Result<Value, ProtocolError> = client.get_json("/api/sessions").await;
        match res {
            Err(ProtocolError::Api { status, message }) => {
                assert_eq!(status, 302);
                assert!(message.contains("/api/restart"), "message: {message}");
            }
            other => panic!("expected a 302 error, got {other:?}"),
        }
        assert_eq!(count.load(Ordering::SeqCst), 1, "the redirect target got a request");

        let res: Result<Value, ProtocolError> = client.post_json("/api/restart", &EmptyBody {}).await;
        assert!(res.is_ok(), "a later request still works: {res:?}");
        server.abort();
    }

    #[test]
    fn t12_st25_final_note_is_read() {
        let surface: SurfaceView = serde_json::from_str(
            r#"{"id":"s1","status":"done","final":{"text":"Chose Yes"}}"#,
        )
        .unwrap();
        assert_eq!(
            surface.final_note,
            Some(serde_json::json!({ "text": "Chose Yes" }))
        );
        let old_name: SurfaceView =
            serde_json::from_str(r#"{"id":"s2","status":"done","finalNote":"Done"}"#).unwrap();
        assert_eq!(old_name.final_note, Some(serde_json::json!("Done")));
        let out = serde_json::to_value(&surface).unwrap();
        assert_eq!(out["final"]["text"], "Chose Yes");
    }

    #[test]
    fn t23_sec08_debug_redacts_token() {
        let secret = "t23-client-secret-token";
        let client = PocketClient::new("http://127.0.0.1:8787", secret).unwrap();
        let dbg = format!("{client:?}");
        assert!(
            !dbg.contains(secret),
            "PocketClient Debug leaked token: {dbg}"
        );
        assert!(
            dbg.contains("***"),
            "PocketClient Debug should print redacted marker: {dbg}"
        );
        assert!(
            dbg.contains("http://127.0.0.1:8787"),
            "PocketClient Debug should preserve base_url: {dbg}"
        );
    }

    // T-94: SEC-11 (request time limit, JSON body size limit).

    /// A server that takes each connection, reads the request head, waits `delay`, and writes
    /// `answer`. With `answer` set to `None`, it never answers.
    async fn t94_spawn_server(
        answer: Option<Vec<u8>>,
        delay: Duration,
    ) -> (String, tokio::task::JoinHandle<()>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let mut held = Vec::new();
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    return;
                };
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    let n = stream.read(&mut tmp).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                }
                match &answer {
                    Some(bytes) => {
                        tokio::time::sleep(delay).await;
                        let _ = stream.write_all(bytes).await;
                        let _ = stream.shutdown().await;
                    }
                    None => held.push(stream),
                }
            }
        });
        (format!("http://{addr}"), handle)
    }

    #[tokio::test]
    async fn t94_sec11_normal_request_times_out() {
        let (base, server) = t94_spawn_server(None, Duration::ZERO).await;
        let client = PocketClient::new(base, "tok")
            .unwrap()
            .with_request_timeout(Duration::from_millis(200));

        let res: Result<Value, ProtocolError> = tokio::time::timeout(
            Duration::from_secs(20),
            client.get_json("/api/sessions"),
        )
        .await
        .expect("a GET to a server that never answers must end with the request time limit");
        match res {
            Err(ProtocolError::Http(err)) => assert!(err.is_timeout(), "got {err:?}"),
            other => panic!("expected a timeout, got {other:?}"),
        }

        let res: Result<Value, ProtocolError> = tokio::time::timeout(
            Duration::from_secs(20),
            client.post_json("/api/restart", &EmptyBody {}),
        )
        .await
        .expect("a POST to a server that never answers must end with the request time limit");
        assert!(
            matches!(&res, Err(ProtocolError::Http(err)) if err.is_timeout()),
            "got {res:?}"
        );
        assert_eq!(
            PocketClient::new("http://127.0.0.1:8787", "tok").unwrap().request_timeout,
            Duration::from_secs(60)
        );
        server.abort();
    }

    fn t94_timed_out<T: std::fmt::Debug>(res: &Result<T, ProtocolError>) -> bool {
        matches!(res, Err(ProtocolError::Http(err)) if err.is_timeout())
    }

    /// SEC-11: the calls to slow routes use the long time limit; other calls use the normal one.
    /// The server answers each request after 250 ms: a normal limit of 50 ms ends a normal call,
    /// and a long limit of 60 s lets a slow-route call get its answer.
    #[tokio::test]
    async fn t94_sec11_slow_routes_use_the_long_limit() {
        assert_eq!(REQUEST_TIMEOUT, Duration::from_secs(60));
        assert_eq!(LONG_REQUEST_TIMEOUT, Duration::from_secs(600));
        let defaults = PocketClient::new("http://127.0.0.1:8787", "tok").unwrap();
        assert_eq!(defaults.timeout_of(RequestLimit::Normal), REQUEST_TIMEOUT);
        assert_eq!(defaults.timeout_of(RequestLimit::Long), LONG_REQUEST_TIMEOUT);
        assert_eq!(defaults.with_token("t2").timeout_of(RequestLimit::Long), LONG_REQUEST_TIMEOUT);

        let answer = b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}".to_vec();
        let (base, server) = t94_spawn_server(Some(answer), Duration::from_millis(250)).await;
        let c = PocketClient::new(base, "tok")
            .unwrap()
            .with_request_timeout(Duration::from_millis(50))
            .with_long_request_timeout(Duration::from_secs(60));
        let apply = GondolinApplyRequest::default();
        let create = GondolinCreateSandbox::default();

        let slow: Vec<(&str, bool)> = vec![
            ("create_session", t94_timed_out(&c.create_session(None, None, true).await)),
            ("fork", t94_timed_out(&c.fork(3, None, true).await)),
            ("remove_worktree", t94_timed_out(&c.remove_worktree(3, false).await)),
            ("switch_branch", t94_timed_out(&c.switch_branch(3, "main", false, None).await)),
            ("check_updates", t94_timed_out(&c.check_updates().await)),
            ("apply_updates", t94_timed_out(&c.apply_updates(false).await)),
            ("apply_updates_with", t94_timed_out(&c.apply_updates_with(false, true).await)),
            ("cleanup_plan", t94_timed_out(&c.cleanup_plan(None, Some(30)).await)),
            ("cleanup_worktrees", t94_timed_out(&c.cleanup_worktrees(&[3]).await)),
            ("cleanup_remove", t94_timed_out(&c.cleanup_remove(&[3], false).await)),
            ("cleanup_worktree_inventory", t94_timed_out(&c.cleanup_worktree_inventory().await)),
            ("cleanup_auto_preview", t94_timed_out(&c.cleanup_auto_preview(None).await)),
            ("gallery_install", t94_timed_out(&c.gallery_install("x", "p").await)),
            ("gallery_update_preview", t94_timed_out(&c.gallery_update_preview("x").await)),
            ("gallery_update_apply", t94_timed_out(&c.gallery_update_apply("x", "p", true).await)),
            ("gallery_source", t94_timed_out(&c.gallery_source("x").await)),
            ("export_design", t94_timed_out(&c.export_design(3, "a", None, "png", None).await)),
            ("check_design", t94_timed_out(&c.check_design(3, "a", None, None, None).await)),
            ("fix_design", t94_timed_out(&c.fix_design(3, "a", None, None, None).await)),
            ("gondolin_create_sandbox", t94_timed_out(&c.gondolin_create_sandbox(&create).await)),
            ("gondolin_stop_sandbox", t94_timed_out(&c.gondolin_stop_sandbox("sb").await)),
            ("gondolin_reset_sandbox", t94_timed_out(&c.gondolin_reset_sandbox("sb").await)),
            ("gondolin_delete_sandbox", t94_timed_out(&c.gondolin_delete_sandbox("sb").await)),
            ("gondolin_sandbox_diff", t94_timed_out(&c.gondolin_sandbox_diff("sb").await)),
            ("gondolin_apply_sandbox", t94_timed_out(&c.gondolin_apply_sandbox("sb", &apply).await)),
        ];
        let cut: Vec<&str> = slow.iter().filter(|(_, t)| *t).map(|(n, _)| *n).collect();
        assert!(cut.is_empty(), "slow-route calls ended by the normal limit: {cut:?}");

        let normal: Vec<(&str, bool)> = vec![
            ("sessions", t94_timed_out(&c.sessions().await)),
            ("gondolin_setup", t94_timed_out(&c.gondolin_setup().await)),
            ("gallery_index", t94_timed_out(&c.gallery_index(true).await)),
            ("cleanup_job", t94_timed_out(&c.cleanup_job().await)),
            ("gallery_uninstall", t94_timed_out(&c.gallery_uninstall("x").await)),
            ("delete_design_comment", t94_timed_out(&c.delete_design_comment(3, "a", "c").await)),
        ];
        let kept: Vec<&str> = normal.iter().filter(|(_, t)| !*t).map(|(n, _)| *n).collect();
        assert!(kept.is_empty(), "normal calls not ended by the normal limit: {kept:?}");
        server.abort();
    }

    /// SEC-11: a download is not a normal request: the request time limit does not end it.
    #[tokio::test]
    async fn t94_sec11_download_has_no_request_timeout() {
        let answer = b"HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: 4\r\nConnection: close\r\n\r\nPNG!".to_vec();
        let (base, server) = t94_spawn_server(Some(answer), Duration::from_millis(600)).await;
        let client = PocketClient::new(base, "tok")
            .unwrap()
            .with_request_timeout(Duration::from_millis(100));

        let bytes = client
            .download_session_file(12, "exports/a.png")
            .await
            .expect("a slow download must not end with the request time limit");
        assert_eq!(bytes, b"PNG!");
        server.abort();
    }

    /// SEC-11: a JSON answer that says it is larger than the limit is refused before it is read.
    #[tokio::test]
    async fn t94_sec11_json_body_over_the_limit_is_refused() {
        let answer = b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 70000000\r\nConnection: close\r\n\r\n[".to_vec();
        let (base, server) = t94_spawn_server(Some(answer), Duration::ZERO).await;
        let client = PocketClient::new(base, "tok").unwrap();

        let res: Result<Value, ProtocolError> = client.get_json("/api/sessions").await;
        let err = res.expect_err("a 70 MB answer must be refused");
        let text = err.to_string();
        assert!(text.contains("larger than 64 MB"), "got {err:?}");
        server.abort();
    }

    /// SEC-11: an answer with no length stops at the limit while it is read.
    #[tokio::test]
    async fn t94_sec11_streamed_body_over_the_limit_is_refused() {
        let mut answer = b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n".to_vec();
        for _ in 0..8 {
            answer.extend_from_slice(b"200\r\n");
            answer.extend(std::iter::repeat_n(b' ', 0x200));
            answer.extend_from_slice(b"\r\n");
        }
        answer.extend_from_slice(b"0\r\n\r\n");
        let (base, server) = t94_spawn_server(Some(answer), Duration::ZERO).await;
        let client = PocketClient::new(base, "tok").unwrap();
        let url = client.build_url("/api/sessions", &[]).unwrap();

        let resp = client.http().get(url.clone()).send().await.unwrap();
        assert_eq!(resp.content_length(), None);
        match read_body_capped(resp, 1024).await {
            Err(ProtocolError::TooLarge { limit }) => assert_eq!(limit, 1024),
            other => panic!("expected TooLarge, got {other:?}"),
        }

        let resp = client.http().get(url).send().await.unwrap();
        let body = read_body_capped(resp, 4096).await.expect("4096 bytes fit");
        assert_eq!(body.len(), 4096);
        server.abort();
    }

    #[tokio::test]
    async fn t106_x237_download_over_cap_fails_readably() {
        // 1. Small cap set in the test: Content-Length over cap fails readably (not "0 MB").
        let answer = b"HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: 2048\r\nConnection: close\r\n\r\nDATA".to_vec();
        let (base, server) = t94_spawn_server(Some(answer), Duration::ZERO).await;
        let client = PocketClient::new(base, "tok")
            .unwrap()
            .with_max_download_bytes(1024);
        assert_eq!(client.with_token("t2").max_download_bytes, 1024);

        let err = client
            .download_session_file(12, "small.bin")
            .await
            .expect_err("2 KB download over 1 KB cap must be refused");
        match &err {
            ProtocolError::TooLarge { limit } => assert_eq!(*limit, 1024),
            other => panic!("expected TooLarge(1024), got {other:?}"),
        }
        let text = err.to_string();
        assert!(
            text.contains("larger than 1 KB"),
            "expected readable KB limit, got {text}"
        );
        server.abort();

        // 2. Small cap set in the test: chunked stream without Content-Length stops at cap.
        let mut chunked = b"HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n".to_vec();
        for _ in 0..4 {
            chunked.extend_from_slice(b"200\r\n");
            chunked.extend(std::iter::repeat_n(b'a', 512));
            chunked.extend_from_slice(b"\r\n");
        }
        chunked.extend_from_slice(b"0\r\n\r\n");
        let (base, server) = t94_spawn_server(Some(chunked), Duration::ZERO).await;
        let client = PocketClient::new(base, "tok")
            .unwrap()
            .with_max_download_bytes(1024);
        let err = client
            .download_session_file(12, "streamed.bin")
            .await
            .expect_err("2 KB streamed download over 1 KB cap must be refused");
        match &err {
            ProtocolError::TooLarge { limit } => assert_eq!(*limit, 1024),
            other => panic!("expected TooLarge(1024), got {other:?}"),
        }
        assert!(err.to_string().contains("larger than 1 KB"), "got {err}");
        let exact = client
            .with_max_download_bytes(2048)
            .download_session_file(12, "streamed.bin")
            .await
            .expect("2 KB download must fit a 2 KB cap");
        assert_eq!(exact.len(), 2048);
        server.abort();

        // 3. Default cap (2 GB): declared 3 GB download is refused before reading.
        let answer = b"HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: 3000000000\r\nConnection: close\r\n\r\nDATA".to_vec();
        let (base, server) = t94_spawn_server(Some(answer), Duration::ZERO).await;
        let client = PocketClient::new(base, "tok").unwrap();

        let err = client
            .download_session_file(12, "big.bin")
            .await
            .expect_err("3 GB download must be refused");
        match &err {
            ProtocolError::TooLarge { limit } => assert_eq!(*limit, MAX_DOWNLOAD_BODY_BYTES),
            other => panic!("expected TooLarge(2 GB), got {other:?}"),
        }
        let text = err.to_string();
        assert!(text.contains("larger than 2 GB"), "got {text}");
        server.abort();
    }
}
