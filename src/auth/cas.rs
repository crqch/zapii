use reqwest::header::{COOKIE, LOCATION, USER_AGENT};
use scraper::{Html, Selector};
use url::Url;

use crate::api::client::{ApiError, CookieState, ZapisyClient};

pub async fn login_usos(
    client: &ZapisyClient,
    username: &str,
    password: &str,
) -> Result<(), ApiError> {
    // 1. Initiate CAS login via `/accounts/login` (NO trailing slash!).
    let start_resp = client.get_raw_unauthenticated("/accounts/login").await?;
    let cas_redirect = if start_resp.status.is_redirection() {
        let loc = start_resp
            .headers
            .get(LOCATION)
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| ApiError::Parse("Missing Location on CAS redirect".to_string()))?;
        client.base_url().join(loc)?
    } else {
        return Err(ApiError::UnexpectedStatus(
            start_resp.status.as_u16(),
            "Expected redirect to CAS login".to_string(),
        ));
    };

    // Maintain a separate cookie jar for the external CAS host during the handshake.
    let mut cas_cookies = CookieState::default();
    let mut current_url = cas_redirect;
    let mut form_html = String::new();

    for _ in 0..5 {
        let mut req = client
            .http()
            .get(current_url.clone())
            .header(USER_AGENT, "zapii/0.1");
        let hdr = cas_cookies.to_cookie_header();
        if !hdr.is_empty() {
            req = req.header(COOKIE, hdr);
        }
        let resp = req.send().await?;
        cas_cookies.ingest_set_cookie_headers(resp.headers());
        if resp.status().is_redirection() {
            let loc = resp
                .headers()
                .get(LOCATION)
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| ApiError::Parse("Missing Location in CAS redirect".to_string()))?;
            let next_url = current_url.join(loc)?;
            // If CAS already bounced straight back with a ticket (SSO), complete callback on Zapisy.
            if next_url.host_str() == client.base_url().host_str() {
                return complete_zapisy_callback(client, next_url).await;
            }
            current_url = next_url;
            continue;
        }
        if !resp.status().is_success() {
            return Err(ApiError::UnexpectedStatus(
                resp.status().as_u16(),
                resp.text().await.unwrap_or_default(),
            ));
        }
        form_html = resp.text().await?;
        break;
    }

    if form_html.is_empty() {
        return Err(ApiError::Parse("Empty CAS login page".to_string()));
    }

    if looks_like_mfa_or_captcha(&form_html) {
        return Err(ApiError::MfaRequired);
    }

    let (action_url, mut fields) = parse_cas_form(&current_url, &form_html)?;
    // Set username/password fields (CAS usually uses `username` + `password`).
    set_or_push(&mut fields, "username", username);
    set_or_push(&mut fields, "password", password);
    if !fields.iter().any(|(k, _)| k == "_eventId") {
        fields.push(("_eventId".to_string(), "submit".to_string()));
    }

    let mut post_req = client
        .http()
        .post(action_url.clone())
        .header(USER_AGENT, "zapii/0.1")
        .form(&fields);
    let hdr = cas_cookies.to_cookie_header();
    if !hdr.is_empty() {
        post_req = post_req.header(COOKIE, hdr);
    }

    let post_resp = post_req.send().await?;
    cas_cookies.ingest_set_cookie_headers(post_resp.headers());
    let status = post_resp.status();

    if status.is_redirection() {
        let mut hop_url = action_url.join(
            post_resp
                .headers()
                .get(LOCATION)
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| ApiError::Parse("Missing Location after CAS submit".to_string()))?,
        )?;
        for _ in 0..6 {
            if hop_url.host_str() == client.base_url().host_str() {
                return complete_zapisy_callback(client, hop_url).await;
            }
            let mut hop_req = client
                .http()
                .get(hop_url.clone())
                .header(USER_AGENT, "zapii/0.1");
            let hdr = cas_cookies.to_cookie_header();
            if !hdr.is_empty() {
                hop_req = hop_req.header(COOKIE, hdr);
            }
            let hop_resp = hop_req.send().await?;
            cas_cookies.ingest_set_cookie_headers(hop_resp.headers());
            if hop_resp.status().is_redirection() {
                let loc = hop_resp
                    .headers()
                    .get(LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .ok_or_else(|| {
                        ApiError::Parse("Missing Location during CAS bounce".to_string())
                    })?;
                hop_url = hop_url.join(loc)?;
                continue;
            }
            let body = hop_resp.text().await.unwrap_or_default();
            if looks_like_mfa_or_captcha(&body) {
                return Err(ApiError::MfaRequired);
            }
            return Err(ApiError::InvalidCredentials);
        }
        return Err(ApiError::Parse("Too many CAS redirects".to_string()));
    }

    let body = post_resp.text().await.unwrap_or_default();
    if looks_like_mfa_or_captcha(&body) {
        return Err(ApiError::MfaRequired);
    }
    Err(ApiError::InvalidCredentials)
}

async fn complete_zapisy_callback(
    client: &ZapisyClient,
    callback_url: Url,
) -> Result<(), ApiError> {
    let resp = client
        .get_raw_unauthenticated(callback_url.as_str())
        .await?;
    let (sessionid, _) = client.cookie_snapshot();
    if !sessionid.is_empty() {
        return Ok(());
    }
    if resp.status.is_redirection() {
        if let Some(loc) = resp.headers.get(LOCATION).and_then(|v| v.to_str().ok()) {
            let next_url = callback_url.join(loc)?;
            let _ = client.get_raw_unauthenticated(next_url.as_str()).await?;
            let (sessionid, _) = client.cookie_snapshot();
            if !sessionid.is_empty() {
                return Ok(());
            }
        }
    }
    Err(ApiError::Parse(
        "CAS callback completed without issuing a Zapisy sessionid cookie".to_string(),
    ))
}

fn parse_cas_form(page_url: &Url, html: &str) -> Result<(Url, Vec<(String, String)>), ApiError> {
    let doc = Html::parse_document(html);
    let form_sel = Selector::parse("form").unwrap();
    let input_sel = Selector::parse("input").unwrap();

    let form = doc
        .select(&form_sel)
        .next()
        .ok_or_else(|| ApiError::Parse("No login form found on CAS page".to_string()))?;

    let action_attr = form.value().attr("action").unwrap_or("");
    let action_url = if action_attr.is_empty() {
        page_url.clone()
    } else {
        page_url.join(action_attr)?
    };

    let mut fields = Vec::new();
    for inp in form.select(&input_sel) {
        let Some(name) = inp.value().attr("name") else {
            continue;
        };
        let kind = inp
            .value()
            .attr("type")
            .unwrap_or("text")
            .to_ascii_lowercase();
        if matches!(kind.as_str(), "hidden" | "submit") {
            let val = inp.value().attr("value").unwrap_or("");
            fields.push((name.to_string(), val.to_string()));
        }
    }
    Ok((action_url, fields))
}

fn set_or_push(fields: &mut Vec<(String, String)>, name: &str, value: &str) {
    if let Some((_, existing)) = fields.iter_mut().find(|(k, _)| k == name) {
        *existing = value.to_string();
    } else {
        fields.push((name.to_string(), value.to_string()));
    }
}

fn looks_like_mfa_or_captcha(html: &str) -> bool {
    let lower = html.to_ascii_lowercase();
    lower.contains("g-recaptcha")
        || lower.contains("h-captcha")
        || lower.contains("turnstile")
        || lower.contains("totp")
        || lower.contains("mfa")
        || lower.contains("two-factor")
        || lower.contains("uwierzytelnianie dwuskładnikowe")
}
