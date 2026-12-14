//! Authentication flows (USOS CAS, Django credentials, cookie import) and long-lived
//! session persistence across CLI/TUI invocations.

pub mod cas;
pub mod django;
pub mod store;

use std::sync::Arc;

use chrono::Utc;
use tracing::info;

use crate::api::client::{ApiError, ReloginFuture, ReloginHook, ZapisyClient};
use crate::api::parsers::profile::parse_profile_html;
use crate::auth::store::{PersistedSession, SecretStore, StoredCredentials};
use crate::config::{AppPaths, AuthConfig, AuthMethod};

#[derive(Clone)]
pub struct AuthService {
    client: Arc<ZapisyClient>,
    store: SecretStore,
    config: AuthConfig,
}

impl AuthService {
    pub fn new(client: Arc<ZapisyClient>, config: AuthConfig, paths: &AppPaths) -> Self {
        let store = SecretStore::new(config.store, paths);
        Self {
            client,
            store,
            config,
        }
    }

    pub fn store(&self) -> &SecretStore {
        &self.store
    }

    /// Loads an existing saved session into the HTTP client if not obviously expired.
    pub fn load_saved_session(&self) -> Option<PersistedSession> {
        let sess = self.store.load_session().ok().flatten()?;
        if !sess.sessionid.is_empty() && !sess.is_likely_expired() {
            self.client
                .set_session_cookies(&sess.sessionid, &sess.csrftoken);
            Some(sess)
        } else {
            None
        }
    }

    pub async fn login_with_credentials(
        &self,
        method: AuthMethod,
        username: &str,
        password: &str,
        remember_credentials: bool,
    ) -> Result<PersistedSession, ApiError> {
        self.client.clear_cookies();
        match method {
            AuthMethod::Usos => cas::login_usos(&self.client, username, password).await?,
            AuthMethod::Django => django::login_django(&self.client, username, password).await?,
            AuthMethod::Cookie => {
                self.client.set_session_cookies(password, "");
            }
        }

        let _ = self.client.ensure_csrf_token().await;
        let verified_username = self.fetch_username_or_fallback(username).await;
        let (sessionid, csrftoken) = self.client.cookie_snapshot();
        if sessionid.is_empty() {
            return Err(ApiError::AuthRequired);
        }

        let now = Utc::now();
        let sess = PersistedSession {
            sessionid,
            csrftoken,
            username: verified_username,
            auth_method: method,
            obtained_at: now,
            last_verified_at: Some(now),
        };
        let _ = self.store.save_session(&sess);

        if remember_credentials && method != AuthMethod::Cookie {
            let _ = self.store.save_credentials(&StoredCredentials {
                method,
                username: username.to_string(),
                password: password.to_string(),
            });
        }

        info!(method = %method, user = ?sess.username, "Authenticated successfully");
        Ok(sess)
    }

    pub async fn import_cookie(
        &self,
        sessionid: &str,
        csrftoken: Option<&str>,
    ) -> Result<PersistedSession, ApiError> {
        self.client
            .set_session_cookies(sessionid.trim(), csrftoken.unwrap_or("").trim());
        let _ = self.client.ensure_csrf_token().await;
        let verified = self.verify_and_update().await?;
        Ok(verified)
    }

    pub async fn verify_and_update(&self) -> Result<PersistedSession, ApiError> {
        let html = self.client.get_text("/users/").await?;
        let profile = parse_profile_html(&html, None);
        let (sessionid, csrftoken) = self.client.cookie_snapshot();
        let existing = self.store.load_session().ok().flatten();
        let now = Utc::now();
        let sess = PersistedSession {
            sessionid,
            csrftoken,
            username: if profile.username.is_empty() {
                existing.as_ref().and_then(|s| s.username.clone())
            } else {
                Some(profile.username)
            },
            auth_method: existing
                .as_ref()
                .map(|s| s.auth_method)
                .unwrap_or(self.config.method),
            obtained_at: existing.as_ref().map(|s| s.obtained_at).unwrap_or(now),
            last_verified_at: Some(now),
        };
        let _ = self.store.save_session(&sess);
        Ok(sess)
    }

    pub async fn logout(&self) {
        let _ = self
            .client
            .get_raw_unauthenticated("/accounts/logout")
            .await;
        self.client.clear_cookies();
        let _ = self.store.clear_session();
        let _ = self.store.clear_credentials();
    }

    async fn fetch_username_or_fallback(&self, fallback: &str) -> Option<String> {
        if let Ok(html) = self.client.get_text("/users/").await {
            let prof = parse_profile_html(&html, None);
            if !prof.username.is_empty() {
                return Some(prof.username);
            }
        }
        if fallback.trim().is_empty() {
            None
        } else {
            Some(fallback.trim().to_string())
        }
    }
}

pub struct AutoReloginHook {
    pub auth: AuthService,
}

impl ReloginHook for AutoReloginHook {
    fn relogin(&self) -> ReloginFuture<'_> {
        Box::pin(async move {
            let creds = self
                .auth
                .store()
                .load_credentials()
                .ok()
                .flatten()
                .ok_or(ApiError::AuthRequired)?;
            self.auth
                .login_with_credentials(creds.method, &creds.username, &creds.password, false)
                .await
                .map(|_| ())
        })
    }
}
