use std::path::PathBuf;

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use tracing::warn;

use crate::config::{AppPaths, AuthMethod, SecretBackend};

const KEYRING_SERVICE: &str = "zapii";
const SESSION_KEYRING_USER: &str = "session";
const CREDS_KEYRING_USER: &str = "credentials";

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("I/O error accessing secret store: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PersistedSession {
    pub sessionid: String,
    pub csrftoken: String,
    pub username: Option<String>,
    pub auth_method: AuthMethod,
    pub obtained_at: DateTime<Utc>,
    pub last_verified_at: Option<DateTime<Utc>>,
}

impl PersistedSession {
    /// Django's default SESSION_COOKIE_AGE in projektzapisy is 14 days (1,209,600s).
    pub fn estimated_expiry(&self) -> DateTime<Utc> {
        self.obtained_at + Duration::days(14)
    }

    pub fn expires_before(&self, dt: DateTime<Utc>) -> bool {
        self.estimated_expiry() <= dt
    }

    pub fn is_likely_expired(&self) -> bool {
        Utc::now() >= self.estimated_expiry()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredCredentials {
    pub method: AuthMethod,
    pub username: String,
    pub password: String,
}

#[derive(Debug, Clone)]
pub struct SecretStore {
    backend: SecretBackend,
    session_file: PathBuf,
    credentials_file: PathBuf,
}

impl SecretStore {
    pub fn new(backend: SecretBackend, paths: &AppPaths) -> Self {
        Self {
            backend,
            session_file: paths.session_file.clone(),
            credentials_file: paths.credentials_file.clone(),
        }
    }

    pub fn load_session(&self) -> Result<Option<PersistedSession>, StoreError> {
        if self.backend == SecretBackend::Keyring {
            if let Some(raw) = try_keyring_get(SESSION_KEYRING_USER) {
                if let Ok(sess) = serde_json::from_str(&raw) {
                    return Ok(Some(sess));
                }
            }
        }
        load_json_file(&self.session_file)
    }

    pub fn save_session(&self, session: &PersistedSession) -> Result<(), StoreError> {
        let json = serde_json::to_string(session)?;
        if self.backend == SecretBackend::Keyring && try_keyring_set(SESSION_KEYRING_USER, &json) {
            // Remove any stale file fallback so secrets stay in keyring only.
            let _ = std::fs::remove_file(&self.session_file);
            return Ok(());
        }
        save_json_file_0600(&self.session_file, &json)
    }

    pub fn clear_session(&self) -> Result<(), StoreError> {
        if self.backend == SecretBackend::Keyring {
            try_keyring_delete(SESSION_KEYRING_USER);
        }
        if self.session_file.exists() {
            std::fs::remove_file(&self.session_file)?;
        }
        Ok(())
    }

    pub fn load_credentials(&self) -> Result<Option<StoredCredentials>, StoreError> {
        if self.backend == SecretBackend::Keyring {
            if let Some(raw) = try_keyring_get(CREDS_KEYRING_USER) {
                if let Ok(creds) = serde_json::from_str(&raw) {
                    return Ok(Some(creds));
                }
            }
        }
        load_json_file(&self.credentials_file)
    }

    pub fn save_credentials(&self, creds: &StoredCredentials) -> Result<(), StoreError> {
        let json = serde_json::to_string(creds)?;
        if self.backend == SecretBackend::Keyring && try_keyring_set(CREDS_KEYRING_USER, &json) {
            let _ = std::fs::remove_file(&self.credentials_file);
            return Ok(());
        }
        save_json_file_0600(&self.credentials_file, &json)
    }

    pub fn clear_credentials(&self) -> Result<(), StoreError> {
        if self.backend == SecretBackend::Keyring {
            try_keyring_delete(CREDS_KEYRING_USER);
        }
        if self.credentials_file.exists() {
            std::fs::remove_file(&self.credentials_file)?;
        }
        Ok(())
    }
}

fn try_keyring_get(account: &str) -> Option<String> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, account).ok()?;
    match entry.get_password() {
        Ok(pw) => Some(pw),
        Err(keyring::Error::NoEntry) => None,
        Err(err) => {
            warn!("Keyring read unavailable ({err}); falling back to file store");
            None
        }
    }
}

fn try_keyring_set(account: &str, value: &str) -> bool {
    let Ok(entry) = keyring::Entry::new(KEYRING_SERVICE, account) else {
        return false;
    };
    match entry.set_password(value) {
        Ok(()) => true,
        Err(err) => {
            warn!("Keyring write unavailable ({err}); falling back to 0600 file store");
            false
        }
    }
}

fn try_keyring_delete(account: &str) {
    if let Ok(entry) = keyring::Entry::new(KEYRING_SERVICE, account) {
        let _ = entry.delete_credential();
    }
}

fn load_json_file<T: serde::de::DeserializeOwned>(path: &PathBuf) -> Result<Option<T>, StoreError> {
    if !path.exists() {
        return Ok(None);
    }
    let raw = std::fs::read_to_string(path)?;
    let parsed = serde_json::from_str(&raw)?;
    Ok(Some(parsed))
}

fn save_json_file_0600(path: &PathBuf, content: &str) -> Result<(), StoreError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, content)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}
