use scraper::{Html, Selector};

use crate::api::client::{ApiError, ZapisyClient};

pub async fn login_django(
    client: &ZapisyClient,
    username: &str,
    password: &str,
) -> Result<(), ApiError> {
    // Trailing slash is required for Django's built-in login view (/accounts/login/).
    let login_page = client.get_raw_unauthenticated("/accounts/login/").await?;
    if !login_page.status.is_success() {
        return Err(ApiError::UnexpectedStatus(
            login_page.status.as_u16(),
            login_page.body,
        ));
    }

    let csrf_input =
        extract_csrf_input(&login_page.body).unwrap_or_else(|| client.cookie_snapshot().1);

    let fields = [
        ("username", username),
        ("password", password),
        ("next", "/users/"),
        ("csrfmiddlewaretoken", csrf_input.as_str()),
    ];

    let resp = client
        .post_form_raw("/accounts/login/", &fields, false)
        .await?;

    if resp.status.is_redirection() {
        let (sessionid, _) = client.cookie_snapshot();
        if sessionid.is_empty() {
            return Err(ApiError::Parse(
                "Login redirect did not include a sessionid cookie".to_string(),
            ));
        }
        return Ok(());
    }

    if resp.body.contains("alert-danger")
        || resp.body.contains("Podany identyfikator")
        || resp.body.contains("Please enter a correct")
    {
        return Err(ApiError::InvalidCredentials);
    }

    let (sessionid, _) = client.cookie_snapshot();
    if !sessionid.is_empty() && resp.status.is_success() {
        return Ok(());
    }

    Err(ApiError::InvalidCredentials)
}

fn extract_csrf_input(html: &str) -> Option<String> {
    let doc = Html::parse_document(html);
    let sel = Selector::parse(r#"input[name="csrfmiddlewaretoken"]"#).ok()?;
    doc.select(&sel)
        .next()
        .and_then(|el| el.value().attr("value"))
        .map(ToString::to_string)
}
