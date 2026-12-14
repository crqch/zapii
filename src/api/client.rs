use std::collections::{BTreeMap, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use chrono::{DateTime, Utc};
use chrono_tz::Europe::Warsaw;
use chrono_tz::Tz;
use reqwest::header::{
    HeaderMap, HeaderValue, ACCEPT_LANGUAGE, COOKIE, DATE, LOCATION, REFERER, SET_COOKIE,
    USER_AGENT,
};
use reqwest::{Method, Response, StatusCode};
use serde::de::DeserializeOwned;
use serde::Serialize;
use thiserror::Error;
use tokio::sync::Mutex;
use tokio::time::Instant;
use tracing::{debug, trace, warn};
use url::Url;

#[derive(Debug, Error)]
pub enum ApiError {
    #[error("Authentication required")]
    AuthRequired,
    #[error("Forbidden (HTTP 403): {0}")]
    Forbidden(String),
    #[error("Not found (HTTP 404): {0}")]
    NotFound(String),
    #[error("Invalid username or password")]
    InvalidCredentials,
    #[error("USOS CAS requires interactive MFA/2FA or CAPTCHA")]
    MfaRequired,
    #[error("HTTP error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("JSON parse error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Unexpected HTTP status {0}: {1}")]
    UnexpectedStatus(u16, String),
    #[error("Parse error: {0}")]
    Parse(String),
    #[error("Invalid URL: {0}")]
    Url(#[from] url::ParseError),
}

pub type ReloginFuture<'a> = Pin<Box<dyn Future<Output = Result<(), ApiError>> + Send + 'a>>;

pub trait ReloginHook: Send + Sync {
    fn relogin(&self) -> ReloginFuture<'_>;
}

#[derive(Debug, Clone, Default)]
pub struct CookieState {
    pub cookies: BTreeMap<String, String>,
}

impl CookieState {
    pub fn sessionid(&self) -> &str {
        self.cookies
            .get("sessionid")
            .map(String::as_str)
            .unwrap_or("")
    }

    pub fn csrftoken(&self) -> &str {
        self.cookies
            .get("csrftoken")
            .map(String::as_str)
            .unwrap_or("")
    }

    pub fn to_cookie_header(&self) -> String {
        self.cookies
            .iter()
            .filter(|(_, v)| !v.is_empty())
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("; ")
    }

    /// Parses Django Set-Cookie headers directly so legacy `SESSION_COOKIE_PATH = '/;HttpOnly'`
    /// and session cookies without Expires/Max-Age are always preserved.
    pub fn ingest_set_cookie_headers(&mut self, headers: &HeaderMap) {
        for val in headers.get_all(SET_COOKIE) {
            let Ok(raw) = val.to_str() else {
                continue;
            };
            let mut segments = raw.split(';');
            let Some(first) = segments.next() else {
                continue;
            };
            let Some((name, cookie_val)) = first.split_once('=') else {
                continue;
            };
            let name = name.trim();
            let cookie_val = cookie_val.trim();
            if name.is_empty() {
                continue;
            }
            let max_age_zero =
                segments.any(|attr| attr.trim().to_ascii_lowercase().starts_with("max-age=0"));
            if max_age_zero || cookie_val.is_empty() || cookie_val == "\"\"" {
                self.cookies.remove(name);
            } else {
                self.cookies
                    .insert(name.to_string(), cookie_val.to_string());
            }
        }
    }
}

#[derive(Debug)]
struct RateLimiter {
    max_per_sec: u32,
    timestamps: Mutex<VecDeque<Instant>>,
}

impl RateLimiter {
    fn new(max_per_sec: u32) -> Self {
        Self {
            max_per_sec: max_per_sec.max(1),
            timestamps: Mutex::new(VecDeque::new()),
        }
    }

    async fn acquire(&self) {
        loop {
            let sleep_dur = {
                let mut guard = self.timestamps.lock().await;
                let now = Instant::now();
                let window = Duration::from_secs(1);
                while let Some(&front) = guard.front() {
                    if now.saturating_duration_since(front) >= window {
                        guard.pop_front();
                    } else {
                        break;
                    }
                }
                if guard.len() < self.max_per_sec as usize {
                    guard.push_back(now);
                    return;
                }
                let oldest = guard.front().copied().unwrap_or(now);
                window.saturating_sub(now.saturating_duration_since(oldest))
                    + Duration::from_millis(2)
            };
            tokio::time::sleep(sleep_dur).await;
        }
    }
}

#[derive(Debug, Clone)]
pub struct RawResponse {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: String,
    pub final_url: Url,
}

#[derive(Debug, Clone)]
pub enum FormOutcome {
    Ok(String),
    Redirect { location: String, body: String },
}

pub struct ZapisyClient {
    base_url: Url,
    cas_url: Url,
    http: reqwest::Client,
    cookies: Arc<RwLock<CookieState>>,
    clock_offset_ms: Arc<AtomicI64>,
    rate_limiter: RateLimiter,
    accept_language: Arc<RwLock<String>>,
    relogin_hook: RwLock<Option<Arc<dyn ReloginHook>>>,
    relogin_lock: Mutex<()>,
}

impl std::fmt::Debug for ZapisyClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ZapisyClient")
            .field("base_url", &self.base_url.as_str())
            .field("cas_url", &self.cas_url.as_str())
            .field(
                "clock_offset_ms",
                &self.clock_offset_ms.load(Ordering::Relaxed),
            )
            .finish()
    }
}

impl ZapisyClient {
    pub fn new(
        base_url: &str,
        cas_url: &str,
        max_rps: u32,
        accept_language: &str,
    ) -> Result<Self, ApiError> {
        let base_url = Url::parse(base_url.trim_end_matches('/'))?;
        let cas_url = Url::parse(cas_url)?;
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(25))
            .connect_timeout(Duration::from_secs(10))
            .build()?;

        Ok(Self {
            base_url,
            cas_url,
            http,
            cookies: Arc::new(RwLock::new(CookieState::default())),
            clock_offset_ms: Arc::new(AtomicI64::new(0)),
            rate_limiter: RateLimiter::new(max_rps),
            accept_language: Arc::new(RwLock::new(accept_language.to_string())),
            relogin_hook: RwLock::new(None),
            relogin_lock: Mutex::new(()),
        })
    }

    pub fn base_url(&self) -> &Url {
        &self.base_url
    }

    pub fn cas_url(&self) -> &Url {
        &self.cas_url
    }

    pub fn http(&self) -> &reqwest::Client {
        &self.http
    }

    pub fn set_relogin_hook(&self, hook: Option<Arc<dyn ReloginHook>>) {
        *self.relogin_hook.write().expect("relogin hook lock") = hook;
    }

    pub fn set_accept_language(&self, lang: &str) {
        *self.accept_language.write().expect("accept-lang lock") = lang.to_string();
    }

    pub fn set_session_cookies(&self, sessionid: &str, csrftoken: &str) {
        let mut guard = self.cookies.write().expect("cookie write lock");
        if sessionid.is_empty() {
            guard.cookies.remove("sessionid");
        } else {
            guard
                .cookies
                .insert("sessionid".to_string(), sessionid.to_string());
        }
        if csrftoken.is_empty() {
            guard.cookies.remove("csrftoken");
        } else {
            guard
                .cookies
                .insert("csrftoken".to_string(), csrftoken.to_string());
        }
    }

    pub fn clear_cookies(&self) {
        self.cookies
            .write()
            .expect("cookie write lock")
            .cookies
            .clear();
    }

    pub fn cookie_snapshot(&self) -> (String, String) {
        let guard = self.cookies.read().expect("cookie read lock");
        (guard.sessionid().to_string(), guard.csrftoken().to_string())
    }

    pub fn has_session(&self) -> bool {
        !self
            .cookies
            .read()
            .expect("cookie read lock")
            .sessionid()
            .is_empty()
    }

    pub fn clock_offset_ms(&self) -> i64 {
        self.clock_offset_ms.load(Ordering::Relaxed)
    }

    pub fn set_clock_offset_ms(&self, offset_ms: i64) {
        self.clock_offset_ms.store(offset_ms, Ordering::Relaxed);
    }

    pub fn server_now_utc(&self) -> DateTime<Utc> {
        let offset = self.clock_offset_ms.load(Ordering::Relaxed);
        Utc::now() + chrono::Duration::milliseconds(offset)
    }

    pub fn server_now_warsaw(&self) -> DateTime<Tz> {
        self.server_now_utc().with_timezone(&Warsaw)
    }

    pub fn resolve_url(&self, path_or_url: &str) -> Result<Url, ApiError> {
        if path_or_url.starts_with("http://") || path_or_url.starts_with("https://") {
            Ok(Url::parse(path_or_url)?)
        } else {
            Ok(self.base_url.join(path_or_url)?)
        }
    }

    fn update_clock_from_headers(&self, headers: &HeaderMap) {
        if let Some(date_hdr) = headers.get(DATE).and_then(|v| v.to_str().ok()) {
            if let Ok(server_dt) = DateTime::parse_from_rfc2822(date_hdr) {
                let server_utc = server_dt.with_timezone(&Utc);
                let offset = server_utc.timestamp_millis() - Utc::now().timestamp_millis();
                self.clock_offset_ms.store(offset, Ordering::Relaxed);
                trace!(
                    offset_ms = offset,
                    "Synced server clock from HTTP Date header"
                );
            }
        }
    }

    fn ingest_headers(&self, headers: &HeaderMap) {
        self.update_clock_from_headers(headers);
        self.cookies
            .write()
            .expect("cookie write lock")
            .ingest_set_cookie_headers(headers);
    }

    pub fn is_login_redirect(&self, location: &str) -> bool {
        let lower = location.to_ascii_lowercase();
        lower.contains("/accounts/login")
            || lower.contains("login.usos")
            || self
                .cas_url
                .host_str()
                .map(|h| lower.contains(&h.to_ascii_lowercase()))
                .unwrap_or(false)
    }

    async fn send_once(
        &self,
        method: Method,
        url: &Url,
        json_body: Option<&serde_json::Value>,
        form_body: Option<&[(String, String)]>,
    ) -> Result<RawResponse, ApiError> {
        self.rate_limiter.acquire().await;
        let mut req = self.http.request(method.clone(), url.clone());
        let lang = self
            .accept_language
            .read()
            .expect("accept-lang lock")
            .clone();
        req = req
            .header(
                USER_AGENT,
                "zapii/0.1 (+https://github.com/iiuni/projektzapisy)",
            )
            .header(ACCEPT_LANGUAGE, lang);

        let (cookie_hdr, csrf) = {
            let guard = self.cookies.read().expect("cookie read lock");
            (guard.to_cookie_header(), guard.csrftoken().to_string())
        };
        if !cookie_hdr.is_empty() {
            req = req.header(COOKIE, cookie_hdr);
        }

        if matches!(
            method,
            Method::POST | Method::PUT | Method::PATCH | Method::DELETE
        ) {
            let referer = self.base_url.join("/timetable/prototype/")?;
            req = req.header(REFERER, referer.as_str());
            if !csrf.is_empty() {
                if let Ok(hv) = HeaderValue::from_str(&csrf) {
                    req = req.header("X-CSRFToken", hv);
                }
            }
        }

        if let Some(body) = json_body {
            req = req.json(body);
        } else if let Some(form) = form_body {
            req = req.form(form);
        }

        let resp: Response = req.send().await?;
        let status = resp.status();
        let headers = resp.headers().clone();
        let final_url = resp.url().clone();
        self.ingest_headers(&headers);
        let body = resp.text().await?;
        debug!(%method, %url, %status, "HTTP response");

        Ok(RawResponse {
            status,
            headers,
            body,
            final_url,
        })
    }

    pub async fn ensure_csrf_token(&self) -> Result<String, ApiError> {
        {
            let guard = self.cookies.read().expect("cookie read lock");
            if !guard.csrftoken().is_empty() {
                return Ok(guard.csrftoken().to_string());
            }
        }
        // /users/ always contains {% csrf_token %} when logged in; fallback to /accounts/login/.
        let users_url = self.resolve_url("/users/")?;
        let resp = self.send_once(Method::GET, &users_url, None, None).await?;
        if resp.status.is_redirection() {
            let login_url = self.resolve_url("/accounts/login/")?;
            let _ = self.send_once(Method::GET, &login_url, None, None).await?;
        }
        Ok(self
            .cookies
            .read()
            .expect("cookie read lock")
            .csrftoken()
            .to_string())
    }

    async fn try_relogin(&self) -> Result<(), ApiError> {
        let hook = self.relogin_hook.read().expect("relogin hook").clone();
        let Some(hook) = hook else {
            return Err(ApiError::AuthRequired);
        };
        let _guard = self.relogin_lock.lock().await;
        // Double check if another task refreshed while we waited? Always let hook decide.
        warn!("Session expired; attempting automatic re-login");
        hook.relogin().await
    }

    pub async fn get_raw_unauthenticated(
        &self,
        path_or_url: &str,
    ) -> Result<RawResponse, ApiError> {
        let url = self.resolve_url(path_or_url)?;
        self.send_once(Method::GET, &url, None, None).await
    }

    pub async fn get_text(&self, path: &str) -> Result<String, ApiError> {
        let mut retried_auth = false;
        loop {
            let mut current_url = self.resolve_url(path)?;
            let mut hops = 0u8;

            let need_relogin = loop {
                let resp = self
                    .send_once(Method::GET, &current_url, None, None)
                    .await?;
                if resp.status.is_redirection() {
                    let loc = resp
                        .headers
                        .get(LOCATION)
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("");
                    if self.is_login_redirect(loc) {
                        break true;
                    }
                    if hops >= 5 || loc.is_empty() {
                        return Err(ApiError::UnexpectedStatus(
                            resp.status.as_u16(),
                            format!("Redirect loop or missing location: {loc}"),
                        ));
                    }
                    current_url = current_url.join(loc)?;
                    hops += 1;
                    continue;
                }
                if resp.status == StatusCode::FORBIDDEN {
                    return Err(ApiError::Forbidden(resp.body));
                }
                if resp.status == StatusCode::NOT_FOUND {
                    return Err(ApiError::NotFound(current_url.to_string()));
                }
                if !resp.status.is_success() {
                    return Err(ApiError::UnexpectedStatus(resp.status.as_u16(), resp.body));
                }
                return Ok(resp.body);
            };

            if need_relogin && !retried_auth {
                retried_auth = true;
                self.try_relogin().await?;
                continue;
            }
            return Err(ApiError::AuthRequired);
        }
    }

    pub async fn get_json<T: DeserializeOwned>(&self, path: &str) -> Result<T, ApiError> {
        let text = self.get_text(path).await?;
        Ok(serde_json::from_str(&text)?)
    }

    pub async fn post_json<B: Serialize, T: DeserializeOwned>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<T, ApiError> {
        let value = serde_json::to_value(body)?;
        let resp = self.post_json_raw(path, &value).await?;
        Ok(serde_json::from_str(&resp.body)?)
    }

    pub async fn post_json_no_content<B: Serialize>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<(), ApiError> {
        let value = serde_json::to_value(body)?;
        let _ = self.post_json_raw(path, &value).await?;
        Ok(())
    }

    async fn post_json_raw(
        &self,
        path: &str,
        value: &serde_json::Value,
    ) -> Result<RawResponse, ApiError> {
        let url = self.resolve_url(path)?;
        let mut retried_auth = false;
        loop {
            let _ = self.ensure_csrf_token().await?;
            let resp = self
                .send_once(Method::POST, &url, Some(value), None)
                .await?;
            if resp.status.is_redirection() {
                let loc = resp
                    .headers
                    .get(LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("");
                if self.is_login_redirect(loc) {
                    if !retried_auth {
                        retried_auth = true;
                        self.try_relogin().await?;
                        continue;
                    }
                    return Err(ApiError::AuthRequired);
                }
                return Err(ApiError::UnexpectedStatus(
                    resp.status.as_u16(),
                    format!("Unexpected redirect to {loc}"),
                ));
            }
            if resp.status == StatusCode::FORBIDDEN {
                return Err(ApiError::Forbidden(resp.body));
            }
            if resp.status == StatusCode::NOT_FOUND {
                return Err(ApiError::NotFound(url.to_string()));
            }
            if !resp.status.is_success() {
                return Err(ApiError::UnexpectedStatus(resp.status.as_u16(), resp.body));
            }
            return Ok(resp);
        }
    }

    pub async fn post_form_raw(
        &self,
        path: &str,
        fields: &[(&str, &str)],
        inject_csrf: bool,
    ) -> Result<RawResponse, ApiError> {
        let url = self.resolve_url(path)?;
        let mut retried_auth = false;
        loop {
            let csrf = if inject_csrf {
                self.ensure_csrf_token().await?
            } else {
                self.cookies
                    .read()
                    .expect("cookie read lock")
                    .csrftoken()
                    .to_string()
            };

            let mut owned: Vec<(String, String)> = fields
                .iter()
                .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                .collect();
            if inject_csrf
                && !csrf.is_empty()
                && !owned.iter().any(|(k, _)| k == "csrfmiddlewaretoken")
            {
                owned.push(("csrfmiddlewaretoken".to_string(), csrf));
            }

            let resp = self
                .send_once(Method::POST, &url, None, Some(&owned))
                .await?;
            if resp.status.is_redirection() {
                let loc = resp
                    .headers
                    .get(LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("");
                if self.is_login_redirect(loc) {
                    if !retried_auth {
                        retried_auth = true;
                        self.try_relogin().await?;
                        continue;
                    }
                    return Err(ApiError::AuthRequired);
                }
            }
            return Ok(resp);
        }
    }

    pub async fn post_form_follow(
        &self,
        path: &str,
        fields: &[(&str, &str)],
    ) -> Result<FormOutcome, ApiError> {
        let resp = self.post_form_raw(path, fields, true).await?;
        if resp.status == StatusCode::FORBIDDEN {
            return Err(ApiError::Forbidden(resp.body));
        }
        if resp.status == StatusCode::NOT_FOUND {
            return Err(ApiError::NotFound(path.to_string()));
        }
        if resp.status.is_redirection() {
            let loc = resp
                .headers
                .get(LOCATION)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_string();
            if loc.is_empty() {
                return Ok(FormOutcome::Redirect {
                    location: loc,
                    body: resp.body,
                });
            }
            let body = self.get_text(&loc).await?;
            return Ok(FormOutcome::Redirect {
                location: loc,
                body,
            });
        }
        if !resp.status.is_success() {
            return Err(ApiError::UnexpectedStatus(resp.status.as_u16(), resp.body));
        }
        Ok(FormOutcome::Ok(resp.body))
    }

    pub async fn sync_clock(&self) -> Result<i64, ApiError> {
        let url = self.resolve_url("/")?;
        let resp = self.send_once(Method::HEAD, &url, None, None).await?;
        if !resp.headers.contains_key(DATE) {
            let _ = self.send_once(Method::GET, &url, None, None).await?;
        }
        Ok(self.clock_offset_ms())
    }
}
