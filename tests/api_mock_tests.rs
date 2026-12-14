use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use chrono::Utc;
use wiremock::matchers::{header, header_exists, method, path};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};

use zapii::api::client::{ApiError, ZapisyClient};
use zapii::api::models::PrototypeAction;
use zapii::auth::{AuthService, AutoReloginHook};
use zapii::config::{AppPaths, AuthConfig, AuthMethod, SecretBackend};

fn test_paths(dir: &tempfile::TempDir) -> AppPaths {
    let base = dir.path().to_path_buf();
    AppPaths {
        config_dir: base.join("cfg"),
        state_dir: base.join("state"),
        config_file: base.join("cfg/config.toml"),
        db_file: base.join("state/zapii.db"),
        session_file: base.join("state/session.json"),
        credentials_file: base.join("state/credentials.json"),
        log_dir: base.join("state/logs"),
        locales_dir: base.join("cfg/locales"),
    }
}

#[tokio::test]
async fn preserves_legacy_httponly_path_session_cookie_across_restarts() {
    let server = MockServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let paths = test_paths(&dir);
    paths.ensure_dirs().unwrap();

    // 1. Django GET /accounts/login/
    Mock::given(method("GET"))
        .and(path("/accounts/login/"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header(
                    "Set-Cookie",
                    "csrftoken=csrf_init_123; Path=/; SameSite=Lax",
                )
                .set_body_string(
                    r#"<form method="POST"><input type="hidden" name="csrfmiddlewaretoken" value="csrf_init_123"></form>"#,
                ),
        )
        .mount(&server)
        .await;

    // 2. Django POST /accounts/login/ returns legacy Path=/;HttpOnly without Expires/Max-Age!
    Mock::given(method("POST"))
        .and(path("/accounts/login/"))
        .respond_with(
            ResponseTemplate::new(302)
                .insert_header("Location", "/users/")
                .append_header(
                    "Set-Cookie",
                    "sessionid=sess_long_999; HttpOnly; Path=/;HttpOnly",
                )
                .append_header("Set-Cookie", "csrftoken=csrf_auth_456; Path=/"),
        )
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/users/"))
        .and(header(
            "Cookie",
            "csrftoken=csrf_auth_456; sessionid=sess_long_999",
        ))
        .respond_with(
            ResponseTemplate::new(200).set_body_string(include_str!("fixtures/profile_en.html")),
        )
        .mount(&server)
        .await;

    let auth_cfg = AuthConfig {
        method: AuthMethod::Django,
        store: SecretBackend::File,
        auto_relogin: false,
    };

    {
        let client = Arc::new(
            ZapisyClient::new(&server.uri(), &format!("{}/cas/", server.uri()), 20, "en").unwrap(),
        );
        let auth = AuthService::new(client.clone(), auth_cfg.clone(), &paths);
        let sess = auth
            .login_with_credentials(AuthMethod::Django, "jan.student", "secret", false)
            .await
            .expect("django login");
        assert_eq!(sess.sessionid, "sess_long_999");
        assert_eq!(sess.username.as_deref(), Some("jan.student"));
    }

    // Simulate brand-new process restart: load saved session without logging in again.
    let client2 = Arc::new(
        ZapisyClient::new(&server.uri(), &format!("{}/cas/", server.uri()), 20, "en").unwrap(),
    );
    let auth2 = AuthService::new(client2.clone(), auth_cfg, &paths);
    let loaded = auth2
        .load_saved_session()
        .expect("session restored from disk");
    assert_eq!(loaded.sessionid, "sess_long_999");
    let prof = client2
        .fetch_profile()
        .await
        .expect("authenticated profile fetch");
    assert_eq!(prof.username, "jan.student");
}

#[tokio::test]
async fn sends_csrf_and_referer_on_actions_and_syncs_clock() {
    let server = MockServer::start().await;
    let client =
        ZapisyClient::new(&server.uri(), &format!("{}/cas/", server.uri()), 20, "en").unwrap();
    client.set_session_cookies("sess_1", "csrf_1");

    let future_date = (Utc::now() + chrono::Duration::seconds(30)).to_rfc2822();

    Mock::given(method("POST"))
        .and(path("/timetable/prototype/action/1001/"))
        .and(header("X-CSRFToken", "csrf_1"))
        .and(header_exists("Referer"))
        .respond_with(ResponseTemplate::new(204).insert_header("Date", future_date))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/records/queue-set-priority/"))
        .and(header("X-CSRFToken", "csrf_1"))
        .respond_with(ResponseTemplate::new(302).insert_header("Location", "/courses/aisd-26z"))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/courses/aisd-26z"))
        .respond_with(
            ResponseTemplate::new(200).set_body_string(include_str!("fixtures/course_detail.html")),
        )
        .mount(&server)
        .await;

    client
        .prototype_action(1001, PrototypeAction::Enqueue)
        .await
        .expect("enqueue 204");

    // Clock offset should be ~+30,000ms (within generous bounds for test jitter).
    let offset = client.clock_offset_ms();
    assert!(offset > 20_000 && offset < 40_000, "offset was {offset}");

    client
        .set_queue_priority(1001, 8)
        .await
        .expect("priority set");
}

struct ReauthResponder {
    hits: Arc<AtomicUsize>,
}

impl Respond for ReauthResponder {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let count = self.hits.fetch_add(1, Ordering::SeqCst);
        let cookie = request
            .headers
            .get("Cookie")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        if count == 0 || !cookie.contains("fresh_sess") {
            ResponseTemplate::new(302).insert_header("Location", "/accounts/login?next=/users/")
        } else {
            ResponseTemplate::new(200).set_body_string(include_str!("fixtures/profile_en.html"))
        }
    }
}

#[tokio::test]
async fn auto_relogin_refreshes_expired_session_and_retries() {
    let server = MockServer::start().await;
    let dir = tempfile::tempdir().unwrap();
    let paths = test_paths(&dir);
    paths.ensure_dirs().unwrap();

    Mock::given(method("GET"))
        .and(path("/accounts/login/"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("Set-Cookie", "csrftoken=c_new; Path=/")
                .set_body_string(
                    r#"<input type="hidden" name="csrfmiddlewaretoken" value="c_new">"#,
                ),
        )
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/accounts/login/"))
        .respond_with(
            ResponseTemplate::new(302)
                .insert_header("Location", "/users/")
                .insert_header("Set-Cookie", "sessionid=fresh_sess; Path=/;HttpOnly"),
        )
        .mount(&server)
        .await;

    let hits = Arc::new(AtomicUsize::new(0));
    Mock::given(method("GET"))
        .and(path("/users/"))
        .respond_with(ReauthResponder { hits: hits.clone() })
        .mount(&server)
        .await;

    let client = Arc::new(
        ZapisyClient::new(&server.uri(), &format!("{}/cas/", server.uri()), 20, "en").unwrap(),
    );
    let auth_cfg = AuthConfig {
        method: AuthMethod::Django,
        store: SecretBackend::File,
        auto_relogin: true,
    };
    let auth = AuthService::new(client.clone(), auth_cfg, &paths);
    auth.store()
        .save_credentials(&zapii::auth::store::StoredCredentials {
            method: AuthMethod::Django,
            username: "jan.student".into(),
            password: "pw".into(),
        })
        .unwrap();
    client.set_session_cookies("stale_sess", "c_old");
    client.set_relogin_hook(Some(Arc::new(AutoReloginHook { auth })));

    let prof = client.fetch_profile().await.expect("relogin succeeded");
    assert_eq!(prof.username, "jan.student");
    assert_eq!(client.cookie_snapshot().0, "fresh_sess");
}

#[tokio::test]
async fn cas_usos_login_multi_hop_and_mfa_detection() {
    let server = MockServer::start().await;
    let client =
        ZapisyClient::new(&server.uri(), &format!("{}/cas/", server.uri()), 20, "en").unwrap();

    Mock::given(method("GET"))
        .and(path("/accounts/login"))
        .respond_with(
            ResponseTemplate::new(302)
                .insert_header("Location", &format!("{}/cas/login?service=x", server.uri())),
        )
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/cas/login"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"<form action="/cas/login" method="POST">
                <input type="hidden" name="execution" value="e1s1"/>
                <input type="hidden" name="_eventId" value="submit"/>
               </form>"#,
        ))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/cas/login"))
        .respond_with(
            ResponseTemplate::new(302).insert_header("Location", "/accounts/login?ticket=ST-123"),
        )
        .mount(&server)
        .await;

    // Wait: CAS POST redirects to /accounts/login?ticket=ST-123 on the same host in this mock;
    // since cas_host == base_host in local mock, the CAS client treats it as callback!
    Mock::given(method("GET"))
        .and(path("/accounts/login"))
        .and(wiremock::matchers::query_param("ticket", "ST-123"))
        .respond_with(
            ResponseTemplate::new(302)
                .insert_header("Location", "/")
                .insert_header("Set-Cookie", "sessionid=cas_sess_777; Path=/;HttpOnly"),
        )
        .with_priority(1)
        .mount(&server)
        .await;

    zapii::auth::cas::login_usos(&client, "jan", "pass")
        .await
        .expect("cas login");
    assert_eq!(client.cookie_snapshot().0, "cas_sess_777");

    // Verify MFA detection returns MfaRequired
    let mfa_server = MockServer::start().await;
    let mfa_client = ZapisyClient::new(
        &mfa_server.uri(),
        &format!("{}/cas/", mfa_server.uri()),
        20,
        "en",
    )
    .unwrap();
    Mock::given(method("GET"))
        .and(path("/accounts/login"))
        .respond_with(
            ResponseTemplate::new(302)
                .insert_header("Location", &format!("{}/cas/login", mfa_server.uri())),
        )
        .mount(&mfa_server)
        .await;
    Mock::given(method("GET"))
        .and(path("/cas/login"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string(r#"<html><div class="g-recaptcha"></div></html>"#),
        )
        .mount(&mfa_server)
        .await;

    let err = zapii::auth::cas::login_usos(&mfa_client, "jan", "pass")
        .await
        .unwrap_err();
    assert!(matches!(err, ApiError::MfaRequired));
}
