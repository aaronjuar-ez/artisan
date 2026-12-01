//! HTTP client for artisan.plus, ported from `plus/connection.py`.
//!
//! [`PlusClient`] owns the session (token, nickname, account), the credential store
//! and the HTTP client. It handles:
//!
//! * login with email and password (`POST` to the auth endpoint),
//! * a stored password for re-login, kept in the [`CredentialStore`] or, if that
//!   fails, in memory,
//! * JSON `GET`, `POST` and `PUT` with the Artisan headers, gzip for large bodies,
//!   and an idempotency key on `POST`,
//! * one re-login and retry on HTTP 401,
//! * an adaptive read timeout: back off to [`config::READ_TIMEOUT_MAX`] after a
//!   timeout, recover by 2 s per success down to [`config::READ_TIMEOUT`].
//!
//! A non-2xx response is returned as a [`Response`], as `requests` does. Use
//! [`Response::raise_for_status`] to turn it into an error.

use std::collections::HashMap;
use std::io::Read;
use std::time::Duration;

use chrono::{DateTime, FixedOffset, NaiveDate, NaiveDateTime, Utc};
use flate2::read::{DeflateDecoder, GzDecoder, ZlibDecoder};
use flate2::write::GzEncoder;
use flate2::Compression;
use serde_json::{json, Value as Json};

use crate::config;
use crate::error::PlusError;
use crate::py::json_truthy;
use crate::util::{extract_account_state, extract_info, AccountState};

/// Seconds the read timeout drops by after each successful response.
const READ_TIMEOUT_STEP: u64 = 2;
/// Pause before retrying a request after re-login (Python: 0.3 s).
const RELOGIN_PAUSE: Duration = Duration::from_millis(300);

/// Identifies the running application in the `User-Agent` and `Accept-Language` headers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientInfo {
    /// Application version, e.g. `"3.5.0"`.
    pub app_version: String,
    /// Operating system name.
    pub os: String,
    /// Operating system version.
    pub os_version: String,
    /// CPU architecture.
    pub os_arch: String,
    /// UI locale such as `"en_US"`. Empty if unknown.
    pub locale: String,
}

impl ClientInfo {
    /// The `User-Agent` header value, `artisan/<version> (<os>; <os version>; <arch>)`.
    #[must_use]
    pub fn user_agent(&self) -> String {
        format!("artisan/{} ({}; {}; {})", self.app_version, self.os, self.os_version, self.os_arch)
    }
}

/// Service URLs. [`Endpoints::default`] gives the production URLs. Tests point these
/// at a local mock server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoints {
    /// Login endpoint.
    pub auth_url: String,
    /// Roast record endpoint.
    pub roast_url: String,
    /// Stock endpoint.
    pub stock_url: String,
    /// Schedule lock endpoint.
    pub lock_schedule_url: String,
    /// Notifications endpoint.
    pub notifications_url: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            auth_url: config::AUTH_URL.to_owned(),
            roast_url: config::ROAST_URL.to_owned(),
            stock_url: config::STOCK_URL.to_owned(),
            lock_schedule_url: config::LOCK_SCHEDULE_URL.to_owned(),
            notifications_url: config::NOTIFICATIONS_URL.to_owned(),
        }
    }
}

/// Secure storage for the account password, the equivalent of the OS keychain.
///
/// The client calls this with [`config::APP_NAME`] as the service and the account
/// email as the account name.
pub trait CredentialStore: Send {
    /// Returns the stored password, or `None` if there is none.
    fn get_password(&self, service: &str, account: &str) -> Result<Option<String>, PlusError>;
    /// Stores a password, replacing any previous one.
    fn set_password(&mut self, service: &str, account: &str, password: &str) -> Result<(), PlusError>;
    /// Removes a stored password. Removing a missing one is not an error.
    fn delete_password(&mut self, service: &str, account: &str) -> Result<(), PlusError>;
}

/// In-memory [`CredentialStore`]. Nothing is written to disk.
#[derive(Debug, Default)]
pub struct MemoryCredentialStore {
    entries: HashMap<(String, String), String>,
}

impl CredentialStore for MemoryCredentialStore {
    fn get_password(&self, service: &str, account: &str) -> Result<Option<String>, PlusError> {
        Ok(self.entries.get(&(service.to_owned(), account.to_owned())).cloned())
    }

    fn set_password(&mut self, service: &str, account: &str, password: &str) -> Result<(), PlusError> {
        self.entries.insert((service.to_owned(), account.to_owned()), password.to_owned());
        Ok(())
    }

    fn delete_password(&mut self, service: &str, account: &str) -> Result<(), PlusError> {
        self.entries.remove(&(service.to_owned(), account.to_owned()));
        Ok(())
    }
}

/// The logged-in state.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Session {
    /// Bearer token, `None` when logged out.
    pub token: Option<String>,
    /// Nickname of the user.
    pub nickname: Option<String>,
    /// Login email. Kept after a disconnect so the client can log in again.
    pub account: Option<String>,
    /// Server-side account ID.
    pub account_id: Option<String>,
    /// Set when the account may only read data.
    pub readonly: bool,
}

/// The result of a successful login.
#[derive(Debug, Clone, PartialEq)]
pub struct AuthOutcome {
    /// Session token.
    pub token: String,
    /// Nickname, if the server sent one.
    pub nickname: Option<String>,
    /// UI language of the user (`"en"` if unknown).
    pub language: String,
    /// User ID.
    pub user_id: Option<String>,
    /// Account ID.
    pub account_id: Option<String>,
    /// Subscription name, if any.
    pub subscription: Option<String>,
    /// Subscription end as sent by the server, if any.
    pub paid_until: Option<String>,
    /// Limits and notifications from the login response.
    pub account_state: AccountState,
    /// Whether the account is read-only.
    pub readonly: bool,
}

/// HTTP method used by [`PlusClient::send`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verb {
    /// `POST`, sent with an `Idempotency-Key`.
    Post,
    /// `PUT`.
    Put,
}

/// A response from the server. The body is already decompressed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    /// HTTP status code.
    pub status: u16,
    /// The `Content-Type` header, or an empty string.
    pub content_type: String,
    /// The decompressed body.
    pub body: Vec<u8>,
}

impl Response {
    /// True if the content type is `application/json`.
    #[must_use]
    pub fn is_json(&self) -> bool {
        self.content_type.trim().starts_with("application/json")
    }

    /// Parses the body as JSON.
    ///
    /// # Errors
    ///
    /// Returns [`PlusError::InvalidResponse`] if the body is empty or not JSON.
    pub fn json(&self) -> Result<Json, PlusError> {
        if self.body.is_empty() {
            return Err(PlusError::InvalidResponse("Empty response.".into()));
        }
        serde_json::from_slice(&self.body).map_err(|e| PlusError::InvalidResponse(e.to_string()))
    }

    /// Returns an error for a 4xx or 5xx status.
    ///
    /// # Errors
    ///
    /// [`PlusError::Unauthorized`] for 401, [`PlusError::RateLimited`] for 429, and
    /// [`PlusError::Status`] for any other error status.
    pub fn raise_for_status(&self) -> Result<(), PlusError> {
        if self.status >= 400 {
            Err(PlusError::from_status(self.status))
        } else {
            Ok(())
        }
    }
}

/// Parses the response of the login endpoint.
///
/// `today` is the current UTC date. It is used for the subscription expiry check
/// (logins are refused [`config::EXPIRED_SUBSCRIPTION_MAX_DAYS`] days after the
/// subscription ended).
///
/// # Errors
///
/// [`PlusError::AuthRejected`] if the response is not JSON, reports failure, lacks a
/// token, or the subscription expired too long ago.
pub fn parse_auth_response(resp: &Response, today: NaiveDate) -> Result<AuthOutcome, PlusError> {
    if resp.status == 204 || !resp.is_json() {
        return Err(PlusError::AuthRejected("empty response".into()));
    }
    let res = resp.json()?;
    let error_text = res.get("error").and_then(Json::as_str).map(str::to_owned);
    let user = res.get("result").and_then(|r| r.get("user"));
    let success = res.get("success").is_some_and(json_truthy);
    let token = user.and_then(|u| u.get("token")).and_then(Json::as_str);
    let (Some(user), Some(token), true) = (user, token, success) else {
        return Err(PlusError::AuthRejected(error_text.unwrap_or_default()));
    };

    let text = |v: &Json, key: &str| extract_info(v, key).and_then(|j| j.as_str().map(str::to_owned));
    let mut outcome = AuthOutcome {
        token: token.to_owned(),
        nickname: text(user, "nickname"),
        language: text(user, "language").unwrap_or_else(|| "en".into()),
        user_id: text(user, "user_id"),
        account_id: None,
        subscription: None,
        paid_until: None,
        account_state: AccountState::default(),
        readonly: user.get("readonly").and_then(Json::as_bool).unwrap_or(false),
    };
    outcome.account_state = extract_account_state(&res);
    if let Some(account) = user.get("account") {
        outcome.account_id = account.get("_id").and_then(Json::as_str).map(str::to_owned);
        outcome.subscription = text(account, "subscription");
        if let Some(paid_until) = text(account, "paidUntil") {
            // dateutil-style parse; an unparseable date does not block the login.
            if let Some(paid_date) = parse_date_loose(&paid_until) {
                let days = (paid_date - today).num_days();
                if days < -config::EXPIRED_SUBSCRIPTION_MAX_DAYS {
                    return Err(PlusError::AuthRejected(error_text.unwrap_or_else(|| "subscription expired".into())));
                }
            }
            outcome.paid_until = Some(paid_until);
        }
    }
    Ok(outcome)
}

/// Reads the date part of a timestamp the way `dateutil` does: the wall-clock date of
/// the text, without converting zones.
fn parse_date_loose(s: &str) -> Option<NaiveDate> {
    let s = s.trim();
    if let Ok(dt) = DateTime::<FixedOffset>::parse_from_rfc3339(s) {
        return Some(dt.naive_local().date());
    }
    NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f")
        .or_else(|_| NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S%.f"))
        .map(|dt| dt.date())
        .or_else(|_| NaiveDate::parse_from_str(s, "%Y-%m-%d"))
        .ok()
}

/// Maps a transport failure from `reqwest` to a [`PlusError`].
fn map_transport(e: &reqwest::Error) -> PlusError {
    let text = e.to_string();
    let lower = text.to_lowercase();
    if e.is_connect() {
        if lower.contains("certificate") || lower.contains("tls") || lower.contains("ssl") {
            PlusError::Tls(text)
        } else {
            PlusError::Offline(text)
        }
    } else if e.is_timeout() {
        PlusError::Timeout(text)
    } else {
        PlusError::Transport(text)
    }
}

fn decode_body(encoding: &str, bytes: Vec<u8>) -> Result<Vec<u8>, PlusError> {
    let mut out = Vec::new();
    let res = match encoding {
        "gzip" | "x-gzip" => GzDecoder::new(bytes.as_slice()).read_to_end(&mut out),
        "deflate" => ZlibDecoder::new(bytes.as_slice())
            .read_to_end(&mut out)
            .or_else(|_| {
                out.clear();
                DeflateDecoder::new(bytes.as_slice()).read_to_end(&mut out)
            }),
        _ => return Ok(bytes),
    };
    res.map(|_| out).map_err(|e| PlusError::InvalidResponse(format!("bad {encoding} body: {e}")))
}

/// The artisan.plus client: session, credentials, HTTP and the read timeout.
pub struct PlusClient {
    http: reqwest::blocking::Client,
    info: ClientInfo,
    endpoints: Endpoints,
    store: Box<dyn CredentialStore>,
    session: Session,
    cached_password: Option<String>,
    read_timeout: u64,
    relogin_pause: Duration,
}

impl std::fmt::Debug for PlusClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never print the password, only that one is cached.
        f.debug_struct("PlusClient")
            .field("session", &self.session)
            .field("cached_password", &self.cached_password.is_some())
            .field("read_timeout", &self.read_timeout)
            .finish_non_exhaustive()
    }
}

impl PlusClient {
    /// Creates a client with a logged-out session.
    ///
    /// # Errors
    ///
    /// Returns [`PlusError::Transport`] if the HTTP client cannot be built.
    pub fn new(info: ClientInfo, endpoints: Endpoints, store: Box<dyn CredentialStore>) -> Result<Self, PlusError> {
        let http = reqwest::blocking::Client::builder()
            .connect_timeout(Duration::from_secs(config::CONNECT_TIMEOUT))
            .build()
            .map_err(|e| PlusError::Transport(e.to_string()))?;
        Ok(Self {
            http,
            info,
            endpoints,
            store,
            session: Session::default(),
            cached_password: None,
            read_timeout: config::READ_TIMEOUT,
            relogin_pause: RELOGIN_PAUSE,
        })
    }

    /// Sets the pause before a retry after re-login (0 in tests).
    pub fn set_relogin_pause(&mut self, pause: Duration) {
        self.relogin_pause = pause;
    }

    /// The current session.
    #[must_use]
    pub fn session(&self) -> &Session {
        &self.session
    }

    /// The bearer token, if logged in.
    #[must_use]
    pub fn token(&self) -> Option<&str> {
        self.session.token.as_deref()
    }

    /// The current read timeout in seconds.
    #[must_use]
    pub fn read_timeout(&self) -> u64 {
        self.read_timeout
    }

    /// The configured endpoints.
    #[must_use]
    pub fn endpoints(&self) -> &Endpoints {
        &self.endpoints
    }

    /// Logs in with `email` and `password`.
    ///
    /// If `store_in_keychain` is set and the credential store accepts the password,
    /// the password is stored there. Otherwise it is kept in memory for re-login.
    ///
    /// # Errors
    ///
    /// [`PlusError::AuthRejected`] if the server refuses the login. Transport errors
    /// are returned unchanged.
    pub fn login(&mut self, email: &str, password: &str, store_in_keychain: bool) -> Result<AuthOutcome, PlusError> {
        self.session.account = Some(email.to_owned());
        let mut keychain_ok = false;
        if store_in_keychain {
            keychain_ok = self.store.set_password(config::APP_NAME, email, password).is_ok();
        }
        self.cached_password = if keychain_ok { None } else { Some(password.to_owned()) };
        self.authenticate(email, password)
    }

    /// Logs in again with the stored password, as on an expired token.
    ///
    /// The password comes from memory, or else from the credential store.
    ///
    /// # Errors
    ///
    /// [`PlusError::NotAuthenticated`] if there is no account or no password. In that
    /// case the credentials are cleared. Otherwise as [`PlusClient::login`].
    pub fn authenticate_stored(&mut self) -> Result<AuthOutcome, PlusError> {
        let Some(email) = self.session.account.clone() else {
            return Err(PlusError::NotAuthenticated);
        };
        let password = match self.cached_password.clone() {
            Some(p) => Some(p),
            None => self.store.get_password(config::APP_NAME, &email).unwrap_or(None),
        };
        match password {
            Some(p) => self.authenticate(&email, &p),
            None => {
                self.clear_credentials(true);
                Err(PlusError::NotAuthenticated)
            }
        }
    }

    fn authenticate(&mut self, email: &str, password: &str) -> Result<AuthOutcome, PlusError> {
        let body = json!({ "email": email, "password": password });
        let auth_url = self.endpoints.auth_url.clone();
        let resp = match self.send(Verb::Post, &auth_url, &body, false, config::COMPRESS_POSTS) {
            Ok(r) => r,
            Err(e @ PlusError::Tls(_)) => {
                self.clear_credentials(true);
                return Err(e);
            }
            Err(e) => return Err(e),
        };
        match parse_auth_response(&resp, Utc::now().date_naive()) {
            Ok(outcome) => {
                self.session.token = Some(outcome.token.clone());
                self.session.nickname = outcome.nickname.clone();
                self.session.account_id = outcome.account_id.clone();
                self.session.readonly = outcome.readonly;
                Ok(outcome)
            }
            Err(e) => {
                self.clear_credentials(true);
                Err(e)
            }
        }
    }

    /// Drops the token but keeps the account and password, so the next request can
    /// log in again. Used when the server rejects the token.
    pub fn disconnect(&mut self) {
        self.session.token = None;
        self.session.nickname = None;
        self.session.account_id = None;
        self.session.readonly = false;
    }

    /// Logs out: clears the session, forgets the account, and removes the stored
    /// password from the credential store.
    pub fn logout(&mut self) {
        self.clear_credentials(true);
    }

    fn clear_credentials(&mut self, remove_from_keychain: bool) {
        let account = self.session.account.take();
        if remove_from_keychain {
            if let Some(email) = &account {
                // A failure to remove the stored password is not fatal: the stored
                // password is simply no longer used after logout.
                let _ = self.store.delete_password(config::APP_NAME, email);
            }
        }
        self.session = Session::default();
        self.cached_password = None;
    }

    fn headers(&self, authorized: bool, decompress: bool) -> Vec<(String, String)> {
        let mut h = vec![
            ("user-agent".to_owned(), self.info.user_agent()),
            ("Accept-Charset".to_owned(), "utf-8".to_owned()),
        ];
        let locale = self.info.locale.to_lowercase().replace('_', "-");
        if !locale.is_empty() {
            h.push(("Accept-Language".to_owned(), locale));
        }
        if authorized {
            if let Some(t) = &self.session.token {
                h.push(("Authorization".to_owned(), format!("Bearer {t}")));
            }
        }
        if decompress {
            h.push(("Accept-Encoding".to_owned(), "deflate, compress, gzip".to_owned()));
        }
        h
    }

    /// Builds headers and body for a JSON request. Returns the body bytes, gzipped
    /// if compression is on and the body is over [`config::POST_COMPRESSION_THRESHOLD`].
    fn json_request(&self, verb: Verb, authorized: bool, compress: bool, data: &Json) -> (Vec<(String, String)>, Vec<u8>) {
        let raw = serde_json::to_vec(data).unwrap_or_default();
        let mut headers = self.headers(authorized, compress);
        headers.push(("Content-Type".to_owned(), "application/json; charset=utf-8".to_owned()));
        if verb == Verb::Post {
            headers.push(("Idempotency-Key".to_owned(), idempotency_key()));
        }
        if compress && raw.len() > config::POST_COMPRESSION_THRESHOLD {
            let mut enc = GzEncoder::new(Vec::new(), Compression::default());
            // Writing to a Vec cannot fail.
            let _ = std::io::Write::write_all(&mut enc, &raw);
            let body = enc.finish().unwrap_or_default();
            headers.push(("Content-Encoding".to_owned(), "gzip".to_owned()));
            (headers, body)
        } else {
            (headers, raw)
        }
    }

    fn execute(
        &mut self,
        method: reqwest::Method,
        url: &str,
        params: &[(&str, &str)],
        headers: &[(String, String)],
        body: Option<Vec<u8>>,
    ) -> Result<Response, PlusError> {
        let mut req = self.http.request(method, url);
        if !params.is_empty() {
            req = req.query(params);
        }
        for (k, v) in headers {
            req = req.header(k.as_str(), v.as_str());
        }
        if let Some(b) = body {
            req = req.body(b);
        }
        req = req.timeout(Duration::from_secs(self.read_timeout));
        let resp = match req.send() {
            Ok(r) => r,
            Err(e) => {
                if e.is_timeout() {
                    self.read_timeout = config::READ_TIMEOUT_MAX;
                }
                return Err(map_transport(&e));
            }
        };
        self.read_timeout = config::READ_TIMEOUT.max(self.read_timeout.saturating_sub(READ_TIMEOUT_STEP));
        let status = resp.status().as_u16();
        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_owned();
        let encoding = resp
            .headers()
            .get(reqwest::header::CONTENT_ENCODING)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .trim()
            .to_lowercase();
        let raw = resp.bytes().map_err(|e| map_transport(&e))?.to_vec();
        let body = decode_body(&encoding, raw)?;
        Ok(Response { status, content_type, body })
    }

    /// Sends a JSON `POST` or `PUT`.
    ///
    /// A 401 on an authorized request triggers one re-login and one retry. If the
    /// re-login fails, the 401 response is returned. Non-2xx responses are returned
    /// as they are.
    ///
    /// # Errors
    ///
    /// Transport errors: [`PlusError::Offline`], [`PlusError::Timeout`],
    /// [`PlusError::Tls`] or [`PlusError::Transport`].
    pub fn send(&mut self, verb: Verb, url: &str, data: &Json, authorized: bool, compress: bool) -> Result<Response, PlusError> {
        let method = match verb {
            Verb::Post => reqwest::Method::POST,
            Verb::Put => reqwest::Method::PUT,
        };
        let (headers, body) = self.json_request(verb, authorized, compress, data);
        let resp = self.execute(method.clone(), url, &[], &headers, Some(body))?;
        if authorized && resp.status == 401 && self.authenticate_stored().is_ok() {
            std::thread::sleep(self.relogin_pause);
            let (headers, body) = self.json_request(verb, authorized, compress, data);
            return self.execute(method, url, &[], &headers, Some(body));
        }
        Ok(resp)
    }

    /// Sends a `GET` with query parameters. Authorized requests log in first if
    /// there is no token, and retry once after a 401 as [`PlusClient::send`] does.
    ///
    /// # Errors
    ///
    /// [`PlusError::NotAuthenticated`] if an authorized request has no session and
    /// cannot log in. Transport errors as [`PlusClient::send`].
    pub fn get(&mut self, url: &str, params: &[(&str, &str)], authorized: bool) -> Result<Response, PlusError> {
        if authorized && self.session.token.is_none() {
            self.authenticate_stored()?;
        }
        let headers = self.headers(authorized, true);
        let resp = self.execute(reqwest::Method::GET, url, params, &headers, None)?;
        if authorized && resp.status == 401 && self.authenticate_stored().is_ok() {
            std::thread::sleep(self.relogin_pause);
            let headers = self.headers(authorized, true);
            return self.execute(reqwest::Method::GET, url, params, &headers, None);
        }
        Ok(resp)
    }
}

/// The `Idempotency-Key` value format used by `uuid.uuid4().hex`.
#[must_use]
pub fn idempotency_key() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info() -> ClientInfo {
        ClientInfo {
            app_version: "2.8.0".into(),
            os: "macOS".into(),
            os_version: "14.0".into(),
            os_arch: "arm64".into(),
            locale: "en_US".into(),
        }
    }

    fn today() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 1).unwrap()
    }

    fn json_resp(body: &Json) -> Response {
        Response {
            status: 200,
            content_type: "application/json; charset=utf-8".into(),
            body: serde_json::to_vec(body).unwrap(),
        }
    }

    // HeaderGeneration

    #[test]
    fn user_agent_format() {
        assert_eq!(info().user_agent(), "artisan/2.8.0 (macOS; 14.0; arm64)");
    }

    #[test]
    fn headers_authorized_with_token() {
        let mut c = PlusClient::new(info(), Endpoints::default(), Box::new(MemoryCredentialStore::default())).unwrap();
        c.session.token = Some("auth_token_123".into());
        let h = c.headers(true, true);
        let get = |k: &str| h.iter().find(|(n, _)| n.eq_ignore_ascii_case(k)).map(|(_, v)| v.clone());
        assert!(get("user-agent").unwrap().contains("artisan/2.8.0"));
        assert_eq!(get("Accept-Charset").as_deref(), Some("utf-8"));
        assert_eq!(get("Authorization").as_deref(), Some("Bearer auth_token_123"));
        assert!(get("Accept-Encoding").unwrap().contains("gzip"));
        assert_eq!(get("Accept-Language").as_deref(), Some("en-us"));
    }

    #[test]
    fn headers_unauthorized_and_no_decompression() {
        let mut c = PlusClient::new(info(), Endpoints::default(), Box::new(MemoryCredentialStore::default())).unwrap();
        c.session.token = Some("auth_token_123".into());
        let h = c.headers(false, false);
        assert!(!h.iter().any(|(n, _)| n == "Authorization"));
        assert!(!h.iter().any(|(n, _)| n == "Accept-Encoding"));
        assert!(h.iter().any(|(n, _)| n == "user-agent"));
    }

    #[test]
    fn headers_skip_empty_locale() {
        let mut i = info();
        i.locale = String::new();
        let c = PlusClient::new(i, Endpoints::default(), Box::new(MemoryCredentialStore::default())).unwrap();
        assert!(!c.headers(false, false).iter().any(|(n, _)| n == "Accept-Language"));
    }

    // DataCompression

    #[test]
    fn large_post_is_gzipped_with_idempotency_key() {
        let c = PlusClient::new(info(), Endpoints::default(), Box::new(MemoryCredentialStore::default())).unwrap();
        let data = json!({"key": "x".repeat(1000)});
        let raw = serde_json::to_vec(&data).unwrap();
        let (headers, body) = c.json_request(Verb::Post, true, true, &data);
        let get = |k: &str| headers.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
        assert_eq!(get("Content-Type").as_deref(), Some("application/json; charset=utf-8"));
        assert_eq!(get("Content-Encoding").as_deref(), Some("gzip"));
        assert_eq!(get("Idempotency-Key").unwrap().len(), 32);
        assert!(body.len() < raw.len());
        let mut out = Vec::new();
        GzDecoder::new(body.as_slice()).read_to_end(&mut out).unwrap();
        assert_eq!(out, raw);
    }

    #[test]
    fn small_post_is_not_compressed() {
        let c = PlusClient::new(info(), Endpoints::default(), Box::new(MemoryCredentialStore::default())).unwrap();
        let data = json!({"key": "small"});
        let raw = serde_json::to_vec(&data).unwrap();
        let (headers, body) = c.json_request(Verb::Post, true, true, &data);
        assert!(!headers.iter().any(|(n, _)| n == "Content-Encoding"));
        assert_eq!(body, raw);
    }

    #[test]
    fn put_has_no_idempotency_key() {
        let c = PlusClient::new(info(), Endpoints::default(), Box::new(MemoryCredentialStore::default())).unwrap();
        let data = json!({"key": "value"});
        let (headers, body) = c.json_request(Verb::Put, true, false, &data);
        assert!(!headers.iter().any(|(n, _)| n == "Idempotency-Key"));
        assert_eq!(body, serde_json::to_vec(&data).unwrap());
    }

    #[test]
    fn compression_disabled_leaves_large_body_alone() {
        let c = PlusClient::new(info(), Endpoints::default(), Box::new(MemoryCredentialStore::default())).unwrap();
        let data = json!({"key": "x".repeat(1000)});
        let (headers, body) = c.json_request(Verb::Post, true, false, &data);
        assert!(!headers.iter().any(|(n, _)| n == "Content-Encoding"));
        assert_eq!(body, serde_json::to_vec(&data).unwrap());
    }

    // Authentication response parsing

    #[test]
    fn auth_success_extracts_token_account_and_limits() {
        let body = json!({
            "success": true,
            "result": {"user": {
                "token": "tok", "nickname": "roaster", "language": "de", "user_id": "u1",
                "readonly": true,
                "account": {"_id": "acc1", "subscription": "pro", "paidUntil": "2099-01-01T00:00:00Z",
                            "limit": {"rlimit": 10, "rused": 3}}
            }},
            "ol": {"rlimit": 10, "rused": 3},
            "pu": "pro",
            "notifications": {"unqualified": 2, "machines": ["m1"]},
        });
        let o = parse_auth_response(&json_resp(&body), today()).unwrap();
        assert_eq!(o.token, "tok");
        assert_eq!(o.nickname.as_deref(), Some("roaster"));
        assert_eq!(o.language, "de");
        assert_eq!(o.user_id.as_deref(), Some("u1"));
        assert_eq!(o.account_id.as_deref(), Some("acc1"));
        assert_eq!(o.subscription.as_deref(), Some("pro"));
        assert!(o.readonly);
        assert_eq!(o.account_state.notifications, 2);
        assert_eq!(o.account_state.machines, vec!["m1"]);
    }

    #[test]
    fn auth_defaults_language_and_readonly() {
        let body = json!({"success": true, "result": {"user": {"token": "t"}}});
        let o = parse_auth_response(&json_resp(&body), today()).unwrap();
        assert_eq!(o.language, "en");
        assert!(!o.readonly);
        assert_eq!(o.nickname, None);
    }

    #[test]
    fn auth_failure_carries_server_message() {
        let body = json!({"success": false, "error": "wrong password"});
        let e = parse_auth_response(&json_resp(&body), today()).unwrap_err();
        assert_eq!(e, PlusError::AuthRejected("wrong password".into()));
    }

    #[test]
    fn auth_204_and_non_json_are_rejected() {
        let r204 = Response { status: 204, content_type: String::new(), body: vec![] };
        assert!(matches!(parse_auth_response(&r204, today()), Err(PlusError::AuthRejected(_))));
        let html = Response { status: 200, content_type: "text/html".into(), body: b"<html>".to_vec() };
        assert!(matches!(parse_auth_response(&html, today()), Err(PlusError::AuthRejected(_))));
    }

    #[test]
    fn auth_refuses_subscription_expired_over_90_days() {
        let body = json!({"success": true, "result": {"user": {"token": "t",
            "account": {"_id": "a", "paidUntil": "2026-08-01T00:00:00Z"}}}});
        // 2026-12-01 - 2026-08-01 = 122 days, past the 90-day limit.
        let e = parse_auth_response(&json_resp(&body), today()).unwrap_err();
        assert!(matches!(e, PlusError::AuthRejected(_)));
    }

    #[test]
    fn auth_accepts_subscription_expired_within_90_days() {
        let body = json!({"success": true, "result": {"user": {"token": "t",
            "account": {"_id": "a", "paidUntil": "2026-10-01T00:00:00Z"}}}});
        // 61 days ago: still within the limit.
        let o = parse_auth_response(&json_resp(&body), today()).unwrap();
        assert_eq!(o.paid_until.as_deref(), Some("2026-10-01T00:00:00Z"));
    }

    #[test]
    fn auth_ignores_unparseable_paid_until() {
        let body = json!({"success": true, "result": {"user": {"token": "t",
            "account": {"_id": "a", "paidUntil": "soon"}}}});
        assert!(parse_auth_response(&json_resp(&body), today()).is_ok());
    }

    #[test]
    fn response_status_mapping() {
        let mk = |status| Response { status, content_type: String::new(), body: vec![] };
        assert_eq!(mk(200).raise_for_status(), Ok(()));
        assert_eq!(mk(401).raise_for_status(), Err(PlusError::Unauthorized));
        assert_eq!(mk(429).raise_for_status(), Err(PlusError::RateLimited));
        assert_eq!(mk(409).raise_for_status(), Err(PlusError::Status { status: 409 }));
        assert_eq!(mk(500).raise_for_status(), Err(PlusError::Status { status: 500 }));
        assert!(mk(0).json().is_err());
    }

    // Credential handling (no network)

    #[test]
    fn logout_clears_session_and_stored_password() {
        let mut store = MemoryCredentialStore::default();
        store.set_password(config::APP_NAME, "a@b.com", "secret").unwrap();
        let mut c = PlusClient::new(info(), Endpoints::default(), Box::new(store)).unwrap();
        c.session.token = Some("t".into());
        c.session.account = Some("a@b.com".into());
        c.logout();
        assert_eq!(c.session(), &Session::default());
        assert!(c.cached_password.is_none());
    }

    #[test]
    fn disconnect_keeps_account() {
        let mut c = PlusClient::new(info(), Endpoints::default(), Box::new(MemoryCredentialStore::default())).unwrap();
        c.session.token = Some("t".into());
        c.session.account = Some("a@b.com".into());
        c.disconnect();
        assert_eq!(c.token(), None);
        assert_eq!(c.session().account.as_deref(), Some("a@b.com"));
    }

    #[test]
    fn authenticate_stored_without_account_is_not_authenticated() {
        let mut c = PlusClient::new(info(), Endpoints::default(), Box::new(MemoryCredentialStore::default())).unwrap();
        assert_eq!(c.authenticate_stored().unwrap_err(), PlusError::NotAuthenticated);
    }

    #[test]
    fn authenticate_stored_without_password_clears_session() {
        let mut c = PlusClient::new(info(), Endpoints::default(), Box::new(MemoryCredentialStore::default())).unwrap();
        c.session.account = Some("a@b.com".into());
        c.session.token = Some("t".into());
        assert_eq!(c.authenticate_stored().unwrap_err(), PlusError::NotAuthenticated);
        assert_eq!(c.session(), &Session::default());
    }

    #[test]
    fn read_timeout_defaults_to_config() {
        let c = PlusClient::new(info(), Endpoints::default(), Box::new(MemoryCredentialStore::default())).unwrap();
        assert_eq!(c.read_timeout(), config::READ_TIMEOUT);
    }

    #[test]
    fn debug_output_hides_password() {
        let mut c = PlusClient::new(info(), Endpoints::default(), Box::new(MemoryCredentialStore::default())).unwrap();
        c.cached_password = Some("hunter2".into());
        assert!(!format!("{c:?}").contains("hunter2"));
    }

    #[test]
    fn idempotency_keys_are_unique_hex() {
        let a = idempotency_key();
        let b = idempotency_key();
        assert_eq!(a.len(), 32);
        assert!(a.chars().all(|ch| ch.is_ascii_hexdigit()));
        assert_ne!(a, b);
    }

    #[test]
    fn gzip_and_deflate_bodies_decode() {
        use flate2::write::ZlibEncoder;
        let mut gz = GzEncoder::new(Vec::new(), Compression::default());
        std::io::Write::write_all(&mut gz, b"hello").unwrap();
        assert_eq!(decode_body("gzip", gz.finish().unwrap()).unwrap(), b"hello");
        let mut z = ZlibEncoder::new(Vec::new(), Compression::default());
        std::io::Write::write_all(&mut z, b"world").unwrap();
        assert_eq!(decode_body("deflate", z.finish().unwrap()).unwrap(), b"world");
        assert_eq!(decode_body("", b"plain".to_vec()).unwrap(), b"plain");
        assert!(decode_body("gzip", b"not gzip".to_vec()).is_err());
    }
}
